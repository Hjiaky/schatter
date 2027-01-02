//! Everything that is not the window: the connections to the servers, the
//! voice call, sound in and out, pictures in and out, files. It runs on a
//! thread of its own; the window sends it [`Cmd`]s and is sent
//! [`Update`]s.
//!
//! Every server in the rail has a connection of its own, all at once, as
//! the web client has; there is one voice call, on one of them. A server
//! is known by its address, spelled one way ([`crate::store::canonical`]).
//!
//! The server is not trusted here either. The core checks what it says;
//! this side adds that nothing it sends starts more threads, queues or
//! decoders than a call can have tracks, and that whatever fails ends the
//! call or the connection, which are then made again, and nothing else.
//!
//! A game over a server is started here too, because the identity that
//! signs what the game sends is here: this side sits at the table (one, on
//! one server, at a time), starts the game thread with the seats the
//! server named and the person's identity (which only the host on that
//! thread uses, never the module), hands what arrives from the table
//! straight to the game, and passes the window a handle to draw from. A
//! game's sounds are played here, with the tones: through the call while
//! there is one, so that the echo canceller knows them.

mod camera;
mod sizes;

pub use camera::{CameraOptions, camera_key};
pub use schatter_core::layers::{SizeSeen, Why};

use std::collections::{BTreeMap, HashMap};
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use schatter_audio::{Backend, Devices, Mixer, Status, Told, VoiceEncoder};
use schatter_core::ephemeral::{self, Broken, Incoming, Piece};
use schatter_core::layers::Choice;
use schatter_core::lifeline::{self, Lifeline, OwnCalls};
use schatter_core::voice::{Call, Source, TrackId, TrackKind, VideoCodec, VoiceEvent};
use schatter_core::wire::{Action, Frame, Layer, Limits, Ready, Request, Video};
use schatter_core::{Closed, Error, Event, Handle, Identity, Options, Session};
use schatter_game::sound::{Bank, Sound};
use schatter_game::{GameHandle, Inlet, Link, Setup};
use schatter_gate::{Gate, Settings};
use schatter_share::{Codec, How, Second};
use schatter_video::Decoder;
use tokio::sync::{mpsc, oneshot};

use crate::fetch::{self, Fetcher, MetaFile, Progress, Upload, Wanted};
use crate::rate::{Plan, Rate};
use crate::stage::Stage;
use crate::store::{MAX_LIST, Saved, Store};

/// A server, by its address as [`crate::store::canonical`] spells it.
pub type Key = String;

/// One of one's identities, as the window is told of it.
#[derive(Debug, Clone, PartialEq)]
pub struct SelfView {
    pub id: String,
    pub name: String,
    /// The servers of the rail it goes to.
    pub servers: Vec<Key>,
}

/// What is asked of encrypted channels: the core's calls of these names.
#[derive(Debug, Clone, PartialEq)]
pub enum EncAsk {
    /// Makes one called so.
    Create(String),
    LetIn(Vec<String>),
    TakeOut(Vec<String>),
    Keepers(Vec<String>),
    /// Begins it anew, without these people.
    Restart(Vec<String>),
    Leave,
    /// These, whom the person was shown, are right.
    Accept(Vec<String>),
    Forget,
    /// Takes one of one's own devices back.
    RemoveDevice(String),
    /// Uses this device again, which another one of one's own removed: as a
    /// new one, that reads what it could.
    Renew,
    /// Begins the connection again: whether this device is taken a server
    /// says only to a new one.
    Anew,
}

/// What the window asks for.
#[derive(Debug)]
pub enum Cmd {
    /// Puts a server into the rail, if it is not there, and connects;
    /// `who`, where given, is the key of the identity that goes there
    /// from now on (one of [`Update::Selves`]).
    Connect {
        address: String,
        invite: Option<String>,
        claim: Option<String>,
        who: Option<String>,
    },
    /// Connects again now. `trust`: the server answered with another key
    /// than it had, and the person takes the new one.
    Retry {
        server: Key,
        trust: bool,
        invite: Option<String>,
    },
    /// The window came to the front: servers given up on are tried.
    LookAgain,
    /// Takes a server out of the rail and closes its connection.
    Remove {
        server: Key,
    },
    /// What an identity (`who`, its key) is called, on every server it
    /// goes to.
    SetName {
        who: String,
        name: String,
    },
    /// Another identity (imported) in place of the first: kept, and every
    /// server the first went to connected to again as it.
    SetIdentity(Identity),
    /// Another identity kept beside the others (made here, or imported);
    /// no server goes to it until one is told to.
    AddIdentity(Identity),
    /// Forgets an identity that is not the first; its servers go to the
    /// first from now on.
    RemoveIdentity(String),
    /// The identity (`who`) that goes to `server` from now on: connected
    /// to again as it.
    UseIdentity {
        server: Key,
        who: String,
    },
    /// The picture of an identity (a PNG, JPEG or GIF), or none, on every
    /// server it goes to.
    SetAvatar {
        who: String,
        data: Option<Vec<u8>>,
    },
    /// Makes a picture chosen here (`path`) into the one behind one's card
    /// (`ui::card::prepare_card`, within `limits`: bytes, width, height),
    /// off the window's thread and one at a time; the window is told what
    /// came of it ([`Update::CardMade`]).
    MakeCard {
        path: std::path::PathBuf,
        limits: (usize, u32, u32),
    },
    /// The picture behind an identity's card (`set_card`), or none, on
    /// every server of it that takes one, and on those that come later
    /// (`syncCard`).
    SetCard {
        who: String,
        data: Option<Vec<u8>>,
    },
    /// A frame as it is.
    Request {
        server: Key,
        request: Request,
    },
    Say {
        server: Key,
        channel: String,
        id: String,
        text: String,
        meta: Option<String>,
    },
    Edit {
        server: Key,
        channel: String,
        id: String,
        text: String,
        meta: Option<String>,
    },
    React {
        server: Key,
        channel: String,
        id: String,
        emoji: String,
        on: bool,
    },
    Delete {
        server: Key,
        channel: String,
        id: String,
    },
    /// An action, under the id the window chose, to know its answer by.
    Act {
        server: Key,
        id: String,
        action: Action,
    },
    /// Something about the encrypted channel `channel` (empty where it is
    /// about none). The window is told the id by which the answer comes
    /// ([`Update::EncAsked`]).
    Enc {
        server: Key,
        channel: String,
        ask: EncAsk,
    },
    /// An ephemeral message, under the id the window chose. Its files are
    /// read from where they are and go after it in pieces, each when the
    /// server has passed on the last.
    Ephemeral {
        server: Key,
        channel: String,
        id: String,
        text: String,
        files: Vec<EphPick>,
        /// Take where a photo was taken out of it before it is sent.
        strip_location: bool,
        ttl: u32,
    },
    /// Stops sending the files of one of ours.
    EphCancel {
        server: Key,
        id: String,
    },
    /// Writes a file held in memory (of an ephemeral message) to `to`.
    SaveBytes {
        name: String,
        data: Arc<Vec<u8>>,
        to: std::path::PathBuf,
    },
    Fetch(Wanted),
    /// Decodes a picture whose bytes the window holds (an ephemeral
    /// message's), in the fetcher's turns.
    Decode {
        wanted: Wanted,
        data: Arc<Vec<u8>>,
    },
    Upload(Upload),
    CancelUpload(u64),
    /// Saves a file of a message to `to`, checked against its hash. No
    /// more than `size`, the size the message names, is read.
    Download {
        server: Key,
        hash: String,
        name: String,
        size: u64,
        to: std::path::PathBuf,
    },
    /// Opens a picture of a message in the system's picture viewer: it is
    /// fetched as [`Cmd::Download`] fetches, checked against its hash, and
    /// written to `opened/` in the program's folder only if its first
    /// bytes are a picture's. No address with the file key leaves the
    /// program (the web's lightbox hands the browser one).
    OpenPicture {
        server: Key,
        hash: String,
        name: String,
        size: u64,
    },
    JoinVoice {
        server: Key,
        channel: String,
    },
    LeaveVoice,
    SetMuted(bool),
    SetDeafened(bool),
    /// What of the microphone is sent; kept for the next start.
    SetGate(Settings),
    /// The key to talk as it is heard while another program is in front
    /// (`elsewhere.rs`): held, which is said again while it is, or let go.
    TalkElsewhere(bool),
    /// Push to talk on or off, and whether its key is held.
    PushToTalk {
        on: bool,
        held: bool,
    },
    Share(bool),
    /// How the screen is shared: a share that runs follows.
    ShareOptions(ShareOptions),
    /// Lets go of the screen the desktop remembers (Wayland's portal): a
    /// share that runs asks which one at once, any other when it starts.
    // Only Linux has a desktop that is asked.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    AskScreen,
    /// What is about cameras.
    Camera(CameraCmd),
    /// In which size a watched picture is to come: `key` is what the stage
    /// calls it.
    Size {
        key: String,
        choice: Choice,
    },
    Watch {
        user: String,
        on: bool,
    },
    /// How loud a voice is played, 0 to 2.
    SetVolume {
        user: String,
        volume: f32,
    },
    /// The sound devices to use, by name; empty is the default.
    Devices {
        input: String,
        output: String,
    },
    /// How loud the sound of someone's screen is played, 0 to 2; 0 is
    /// muted.
    SetScreenVolume {
        user: String,
        volume: f32,
    },
    /// The microphone tested outside a call: its level, and whether the
    /// gate hears a voice, without anything sent.
    MicTest(bool),
    /// Hear what the others hear (in a call or a test).
    Monitor(bool),
    /// Take what the speakers play out of the microphone.
    EchoCancellation(bool),
    /// Asks `to` for their attention, with a line that may be empty.
    Poke {
        server: Key,
        to: String,
        text: String,
    },
    /// A tone, at a volume of 0 to 1.
    Cue {
        tone: schatter_audio::Tone,
        volume: f32,
    },
    /// The sound of a case being opened (`crate::unbox`), played here
    /// after what plays here already; `None` stops what plays here.
    Unbox(Option<Vec<f32>>),
    /// A short sound of this side's own, heard at once over what plays: a
    /// piece laid into the crucible (`crate::unbox::laid_sound`).
    Tap(Vec<f32>),
    /// Plays a sound file of a message of the chat (`id` names it for the
    /// window): fetched, held to the hash its author signed, decoded and
    /// played here, up to [`schatter_audio::FILES`] at once (the one that
    /// started longest ago makes way); `None` stops all of them.
    PlayFile(Option<PlayFile>),
    /// Stops the file of the chat `id` that plays, or is on its way.
    StopFile(String),
    /// Plays a sound or a film the window holds (an ephemeral message's,
    /// checked against its signed hash as it came), under this id.
    PlayHeld {
        id: String,
        film: bool,
        data: Arc<Vec<u8>>,
    },
    /// A sound of the soundboard, from the server's files or from one's
    /// own, at a volume of 0 to 1.
    PlaySound {
        sound: SoundFrom,
        volume: f32,
    },
    /// How loud the soundboard is now: what plays takes it at once.
    SoundVolume(f32),
    /// Whether the server passes on nothing of this person in the call
    /// (a moderator's mute, or a channel one may only listen in): the
    /// microphone is not taken then, and a sound stops.
    Silenced(bool),
    /// Make a table in this channel, sit down at it and post an invitation
    /// there.
    Invite {
        server: Key,
        channel: String,
        /// The game's id (`play::GAMES`), and how many play.
        game: &'static str,
        seats: u32,
    },
    /// Sit down at a table someone invited to, for a game this program has.
    JoinTable {
        server: Key,
        table: String,
        channel: String,
        game: &'static str,
        seats: u32,
    },
    /// Get up from the table, if this client sits at one.
    LeaveTable,
    /// One of the sounds a game may ask for, heard here only.
    GameSound(Sound),
}

/// A file of a message to be played in the chat.
#[derive(Debug, Clone)]
pub struct PlayFile {
    pub id: String,
    /// A film (its sender said `video/…`), else a sound.
    pub film: bool,
    pub server: Key,
    pub hash: String,
    pub name: String,
    pub size: u64,
}

/// How a file of the chat that is played stands.
#[derive(Debug, Clone, PartialEq)]
pub enum Playing {
    /// Being fetched and checked, then decoded.
    Checking,
    Sounding,
    /// Over, or stopped.
    Done,
    Failed(String),
}

/// Requests for a file of the chat that run at once, those that were
/// given up on included: they end by themselves, each within a minute.
const FILES_UNDER_WAY: usize = 2;

/// A file picked for an ephemeral message.
#[derive(Debug, Clone, PartialEq)]
pub struct EphPick {
    pub path: std::path::PathBuf,
    pub name: String,
    pub spoiler: bool,
}

/// Why a file of an ephemeral message will not arrive, as a word the
/// window says in its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EphWhy {
    /// A piece did not fit.
    Damaged,
    /// Whole, but not what its author signed.
    NotSigned,
    /// More than is held here at once.
    TooMuch,
}

/// Where a sound of the soundboard is.
#[derive(Debug, Clone, PartialEq)]
pub enum SoundFrom {
    /// A server's sound, by its file's hash (`/api/file/{hash}`).
    Server { server: Key, file: String },
    /// One of this person's own, kept on this device.
    Own(std::path::PathBuf),
}

impl SoundFrom {
    /// What the sound is known by while it plays (`Update::SoundPlaying`).
    pub fn key(&self) -> String {
        match self {
            SoundFrom::Server { server, file } => format!("{server} {file}"),
            SoundFrom::Own(path) => path.display().to_string(),
        }
    }
}

/// Sounds kept decoded at once.
const DECODED: usize = 16;

/// What the window asks about cameras ([`Cmd::Camera`]).
#[derive(Debug)]
pub enum CameraCmd {
    /// Which there are: answered with [`Update::Cameras`].
    List,
    /// Turns the camera on for its owner to look at, or off again unless
    /// others see it.
    Look(bool),
    /// Shows it to the others, or to nobody any more.
    Show(bool),
    Options(CameraOptions),
    /// Someone else's, live or not.
    Watch {
        user: String,
        on: bool,
    },
}

/// How the screen is shared.
#[derive(Debug, Clone, PartialEq)]
pub struct ShareOptions {
    /// `screen`, `monitor:<n>`, `window:<id>`.
    pub target: String,
    pub pointer: bool,
    pub fps: u32,
    /// The widest and highest a picture is sent.
    pub max: (u32, u32),
    /// Megabits a second; 0: from size and pictures a second.
    pub mbit: u32,
    /// Text and code (sharp) or games and video (smooth).
    pub motion: bool,
    /// The screen's sound too.
    pub sound: bool,
    /// The programs whose sound that is, by name (Linux); `None` for
    /// every program.
    pub programs: Option<Vec<String>>,
    /// Encoded by the graphics card, where it can.
    pub gpu: bool,
}

impl Default for ShareOptions {
    fn default() -> Self {
        Self {
            target: "screen".into(),
            pointer: true,
            fps: SHARE_FPS,
            max: SHARE_MAX,
            mbit: 0,
            motion: false,
            sound: false,
            programs: None,
            gpu: false,
        }
    }
}

impl ShareOptions {
    /// Bits a second: as chosen, or from the web client's table, held
    /// under what the server passes on.
    pub fn bitrate(&self, server_mbit: u32) -> u32 {
        let auto = || {
            let (base, step) = match self.max.1 {
                0..=720 => (1.5f32, [1.5f32, 2.5, 4.0]),
                721..=1080 => (2.5, [2.5, 4.0, 8.0]),
                1081..=1440 => (4.0, [4.0, 7.0, 12.0]),
                _ => (5.0, [5.0, 10.0, 16.0]),
            };
            let _ = base;
            let at = match self.fps {
                0..=15 => 0,
                16..=30 => 1,
                _ => 2,
            };
            step[at] * if self.motion { 1.5 } else { 1.0 }
        };
        let mbit = if self.mbit > 0 {
            self.mbit as f32
        } else {
            auto()
        };
        let cap = server_mbit.max(1) as f32 * 0.9;
        (mbit.min(cap) * 1_000_000.0) as u32
    }
}

/// How a server's connection is.
#[derive(Debug, Clone, PartialEq)]
pub enum ConnStatus {
    Connecting,
    Online,
    /// A try again is under way, after a lost connection.
    Reconnecting,
    /// An attempt did not reach the server; the next is waited for. `tries`
    /// is the number of the one to come, of [`crate::retry::LIMIT`].
    Offline {
        tries: u32,
    },
    /// Eight attempts in a row did not reach it: nothing more is tried
    /// until the person asks.
    Unreachable,
    /// It takes new members only with an invite. `invalid`: one was given
    /// and the server did not take it.
    NeedsInvite {
        invalid: bool,
    },
    /// It cannot be connected to, and why (in the person's words, from the
    /// web client's keys, or the server's own). Also what a moderator did:
    /// kicked or banned, which is not undone by trying again by itself.
    /// `changed`: another key answered at its address.
    Failed {
        why: String,
        changed: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct VoiceStatus {
    /// The server and channel being joined or joined.
    pub server: Option<Key>,
    pub channel: Option<String>,
    /// Whether sound flows.
    pub connected: bool,
    pub sharing: bool,
    /// Others see this person's camera, or are about to.
    pub camera: bool,
    /// Why the microphone or the speakers are not there, if they are not.
    pub no_input: Option<String>,
    pub no_output: Option<String>,
}

/// What a share sends right now, as it was counted here: the web
/// client's `ShareStats`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShareStats {
    pub width: u32,
    pub height: u32,
    /// Pictures sent in the last second.
    pub fps: u32,
    pub mbit: f32,
    /// What keeps it below what was asked for, if anything does.
    pub limit: Option<ShareLimit>,
    /// Whether the graphics card encodes it, not the processor.
    pub hardware: bool,
    /// Only the small size is sent: nobody who watches has use for more.
    pub small: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShareLimit {
    /// Capturing and encoding take longer than a picture's time.
    Processor,
    /// The connection does not carry more.
    Connection,
}

/// What the window is told of a second of a share. `asked`: pictures a
/// second the settings say; `short`: whether the connection holds the share
/// below its ceiling.
///
/// A look that found the screen as it was counts as a picture, although
/// nothing was sent for it: whoever watches has it. So a page that is read
/// is shown at the rate it is looked at, not as one picture a second.
fn share_stats(did: &Second, asked: u32, plan: Plan, short: bool) -> ShareStats {
    let fps = did.pictures + did.still;
    // The processor is the limit when the work on one picture takes
    // nearly the time there is for one, and fewer came of it than were
    // to.
    let slow = work_on_one(did).saturating_mul(u64::from(did.fps)) > 900_000
        && (fps + did.skipped) * 10 < did.fps * 9;
    let limit = if slow {
        Some(ShareLimit::Processor)
    } else if short || plan.held || plan.fps < asked {
        Some(ShareLimit::Connection)
    } else {
        None
    };
    ShareStats {
        width: did.width,
        height: did.height,
        fps,
        mbit: did.bytes as f32 * 8.0 / 1e6,
        limit,
        hardware: did.hardware,
        small: false,
    }
}

/// Microseconds the work on one picture took on average, of those that were
/// encoded; 0 where none was.
fn work_on_one(did: &Second) -> u64 {
    let worked = u64::from(did.pictures + did.skipped).max(1);
    (did.grab_us + did.fit_us + did.encode_us) / worked
}

/// A game at a table, as the window gets it.
pub struct Started {
    /// The game's id (`play::GAMES`).
    pub game: &'static str,
    pub server: Key,
    pub handle: GameHandle,
    pub table: String,
    pub seat: Option<u32>,
    pub seats: Vec<String>,
}

impl std::fmt::Debug for Started {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Started({}, seat {:?})", self.table, self.seat)
    }
}

/// The table this client sits at: one at a time, on one server.
struct AtTable {
    server: Key,
    id: String,
    /// The game the table is for, and how many play it.
    game: &'static crate::play::GameInfo,
    seats: usize,
    /// Who the server last said sits there.
    users: Vec<String>,
    /// Where what arrives goes, once the game runs.
    inlet: Option<Inlet>,
}

/// A table this client sits at whose game has not begun: it waits for as
/// many to sit down as the invitation said play.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waiting {
    pub server: Key,
    pub table: String,
    /// The game's id (`play::GAMES`).
    pub game: &'static str,
    /// How many sit there, and how many are asked for.
    pub here: usize,
    pub seats: usize,
}

/// What a game sends on its way to the table: handed from the game thread
/// to this one, never waited for. A full queue drops it, and the others'
/// games stop at the gap rather than go on without it.
struct TableLink {
    table: String,
    out: mpsc::Sender<(String, Vec<u8>)>,
}

impl Link for TableLink {
    fn send(&mut self, _from: &str, sealed: Vec<u8>) {
        let _ = self.out.try_send((self.table.clone(), sealed));
    }
}

/// Sealed messages waiting between the game thread and the connection.
const SEALED: usize = 64;

/// Why a game at a table ended when the server stopped listing tables, in
/// the person's language (`games.ended.off`, as the web client says it).
pub fn games_off() -> String {
    crate::ui::i18n::t("games.ended.off")
}

/// What the window is told.
#[derive(Debug)]
pub enum Update {
    Status {
        server: Key,
        status: ConnStatus,
    },
    /// Logged in: everything the server says is there.
    Online {
        server: Key,
        ready: Box<Ready>,
    },
    /// A frame from a server, for the window's state.
    Frame {
        server: Key,
        frame: Box<Frame>,
    },
    Voice(VoiceStatus),
    /// Why voice is not there, to stay until it is read: `failed` where the
    /// call was wanted and did not come (the panel says "Voice
    /// unavailable"), else a call that ended on purpose or a server that
    /// gave up (`voice.error` of the web client).
    VoiceError {
        text: String,
        failed: bool,
    },
    /// What the share sends, once a second while there is one; `None`
    /// when it ended.
    Share(Option<ShareStats>),
    /// In which size someone's picture comes: `key` is what the stage calls
    /// it.
    Size {
        key: String,
        seen: SizeSeen,
    },
    /// The cameras there are.
    Cameras(Vec<schatter_share::Found>),
    /// The camera failed, and why: it is off.
    CameraTrouble(String),
    /// How loud each voice is right now (user, 0..1).
    Levels(Vec<(String, f32)>),
    /// Whether the screen of `user` that is watched comes with sound.
    ScreenSound {
        user: String,
        on: bool,
    },
    /// The microphone, while a call or a test takes it: its level in
    /// dBFS, and whether the gate lets it through. `None` once neither does.
    Mic(Option<(f32, bool)>),
    /// Something the person should read.
    Notice(String),
    /// Why the microphone test did not start (`None`: it did, or ended):
    /// stays under the test, as the web client's `voice.error` does.
    TestError(Option<String>),
    /// A poke is on its way to `to` under this id: the server answers
    /// with `poked` or with an error that names it.
    Poking {
        server: Key,
        id: String,
        to: String,
    },
    /// A message could not be sent.
    /// What was asked of an encrypted channel went out: with the id its
    /// answer names, if there will be one. Or why it did not. `channel` is
    /// that of a new one, which has its id only now, and else empty.
    EncAsked {
        server: Key,
        channel: String,
        act: Result<Option<String>, String>,
    },
    NotSent {
        server: Key,
        id: String,
        why: String,
    },
    Picture {
        wanted: Wanted,
        picture: Option<fetch::Picture>,
    },
    /// The picture of one of one's identities (`card`: the one behind its
    /// card) as it is kept here, for the profile to show where no server
    /// in view has it.
    Own {
        who: String,
        card: bool,
        picture: Option<fetch::Picture>,
    },
    /// One's identities, the first first, and the servers each goes to.
    Selves(Vec<SelfView>),
    /// A picture chosen for one's card, made ready to send, or why not.
    CardMade(Result<Vec<u8>, String>),
    /// A picture not fetched now, its server's share of the fetcher being
    /// full: to be asked for again, not taken for missing.
    PictureLater(Wanted),
    Upload {
        local: u64,
        progress: Progress,
    },
    /// A file of an ephemeral message is whole and is what its author
    /// signed. Held in memory only.
    /// `author` signed the message, which with `id` names it: an id can
    /// come again from someone else once a transfer ended.
    EphFile {
        server: Key,
        id: String,
        author: String,
        file: usize,
        data: Arc<Vec<u8>>,
    },
    /// How much of a file of an ephemeral message arrived, or of one of
    /// ours went out.
    EphGot {
        server: Key,
        id: String,
        author: String,
        file: usize,
        got: u64,
    },
    /// A file of an ephemeral message will not arrive.
    EphBroken {
        server: Key,
        id: String,
        author: String,
        file: usize,
        why: EphWhy,
    },
    /// One of ours was not (wholly) sent.
    EphFailed {
        server: Key,
        id: String,
        why: String,
    },
    /// What one of ours holds, as it was read to be sent: the window shows
    /// it from that, as the web client shows what it sent.
    EphOwn {
        server: Key,
        id: String,
        files: Vec<Arc<Vec<u8>>>,
    },
    /// One of ours was refused before it went anywhere (a file that does
    /// not read, no connection): what was written is the window's to give
    /// back.
    EphRefused {
        server: Key,
        id: String,
        why: String,
    },
    /// The server refused an edit: the text that was sent is the window's
    /// to give back for another try.
    EditRefused {
        server: Key,
        channel: String,
        id: String,
        text: String,
        why: String,
    },
    /// The connection to `server` ended: what was on its way is not coming.
    EphLost {
        server: Key,
    },
    /// How a file of the chat that was asked to be played stands.
    FilePlay {
        id: String,
        how: Playing,
    },
    /// A download ended; `None`: it is where it was asked to be.
    Saved {
        name: String,
        error: Option<String>,
    },
    /// A picture to open ([`Cmd::OpenPicture`]): where it was kept, or why
    /// it was not.
    Opened {
        name: String,
        got: Result<std::path::PathBuf, String>,
    },
    /// Which sound of the soundboard plays now, by [`SoundFrom::key`]; none
    /// once it ended or was stopped.
    SoundPlaying(Option<String>),
    /// The table this client waits at, or none: it began, or it is over.
    Waiting(Option<Waiting>),
    /// A game at a table started: the window draws it.
    Game(Box<Started>),
    /// The game at the table ended from outside, and why.
    GameOver {
        server: Key,
        table: String,
        why: String,
    },
}

/// What one's own shared screen is known by on the stage, in small.
pub const OWN_SCREEN: &str = "own";
/// And one's own camera.
pub const OWN_CAMERA: &str = "own-camera";

/// The widest and highest a shared screen is sent.
const SHARE_MAX: (u32, u32) = (1280, 720);
const SHARE_FPS: u32 = 10;
/// Video tracks decoded at once: as many screens and cameras as can be
/// watched (`ui::MAX_WATCHED`), and a server that sends more gets no more
/// threads for them.
const MAX_DECODERS: usize = crate::ui::MAX_WATCHED;
/// Updates the window has not taken yet.
const UPDATES: usize = 1024;
/// Updates of this side's own kept while the window takes nothing: the
/// notices among them up to the first number, all of them up to the
/// second (statuses of 32 servers and 64 uploads, 256 pictures fetched).
const UNTOLD: usize = 256;
const UNTOLD_KEPT: usize = 1024;
/// How often a voice connection that broke is made again before the
/// person is asked.
const VOICE_TRIES: u32 = 5;
/// A pause in capture longer than this (muted, or a device that stalled)
/// makes the voice gate forget what it held: it is from before.
const CAPTURE_GAP: Duration = Duration::from_millis(200);
/// Uploads running at once; the rest wait their turn.
const UPLOADS_AT_ONCE: usize = 2;
/// Uploads known at once, running or waiting.
const MAX_UPLOADS: usize = 64;
/// The most a download may be, whatever its message says: the file is
/// held in memory until its hash is checked.
const MAX_DOWNLOAD: u64 = 2 << 30;
/// Downloads running at once, and waiting, at most.
const DOWNLOADS_AT_ONCE: usize = 2;
const DOWNLOADS_QUEUED: usize = 16;
/// Sends to one server waiting for room in its queue, at most: past that
/// it reads nothing, and what is sent to it fails at once.
const OUTBOX: usize = 64;
/// How long the leaving of a call is waited for when the window is gone:
/// it takes at most twice the core's 3 s.
const LAST_SENDS: Duration = Duration::from_secs(6);
/// How long a connection has to have lasted for the wait before the next
/// try to start again from a second.
const STAYED_UP: Duration = Duration::from_secs(30);
/// How long the server has to hand out a ticket for an upload.
const TICKET_WITHIN: Duration = Duration::from_secs(15);
/// Bytes of other people's ephemeral files held here while they arrive,
/// and transfers at once, whatever servers send.
const EPH_HELD: u64 = 64 * 1024 * 1024;
const EPH_TRANSFERS: usize = 32;

/// One of our ephemeral messages, its files going out.
struct EphOut {
    /// As they go out, sealed or not, and how large each is by itself.
    files: Vec<Arc<Vec<u8>>>,
    sizes: Vec<u64>,
    /// Where the next piece starts.
    file: usize,
    at: usize,
    /// The piece last sent: its file, and where it ends.
    last: Option<(usize, u64)>,
    piece: usize,
}

/// The network's ends of what goes between it and the window. They are
/// there before it is: it starts once it is known who one is ([`start`]).
pub struct Ends {
    cmds: mpsc::UnboundedReceiver<Cmd>,
    updates: mpsc::Sender<Update>,
}

pub fn ends() -> (mpsc::UnboundedSender<Cmd>, mpsc::Receiver<Update>, Ends) {
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    // What the window has not taken yet. When it is full, frames wait
    // here, the core stops reading, and a server that floods finds that
    // nobody is listening: the flood stays on its side.
    let (update_tx, update_rx) = mpsc::channel(UPDATES);
    let ends = Ends {
        cmds: cmd_rx,
        updates: update_tx,
    };
    (cmd_tx, update_rx, ends)
}

pub fn start(
    identity: Identity,
    store: Arc<Store>,
    stage: Stage,
    player: crate::film::Players,
    gate: Settings,
    trace: bool,
    ends: Ends,
) {
    let Ends {
        cmds: cmd_rx,
        updates: update_tx,
    } = ends;
    let spawned = std::thread::Builder::new()
        .name("net".into())
        .spawn(move || {
            let runtime = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime,
                Err(e) => {
                    let _ = update_tx.try_send(Update::Notice(e.to_string()));
                    return;
                }
            };
            runtime.block_on(
                Worker::new(identity, store, stage, player, gate, trace, update_tx).run(cmd_rx),
            );
        });
    if let Err(e) = spawned {
        log::error!("no thread for the network: {e}");
    }
}

/// [`ends`] and [`start`] in one, for the tests here.
#[cfg(test)]
pub(crate) fn started(
    identity: Identity,
    store: Arc<Store>,
    stage: Stage,
    player: crate::film::Players,
    gate: Settings,
    trace: bool,
) -> (mpsc::UnboundedSender<Cmd>, mpsc::Receiver<Update>) {
    let (cmds, updates, ends) = ends();
    start(identity, store, stage, player, gate, trace, ends);
    (cmds, updates)
}

/// One server's connection.
struct Conn {
    invite: Option<String>,
    claim: Option<String>,
    /// The server's key, once known.
    pin: Option<String>,
    /// Whether this server was ever reached in this run.
    reached: bool,
    handle: Option<Handle>,
    /// The task that reads the session; dropping its session closes it.
    reader: Option<tokio::task::JoinHandle<()>>,
    /// Counts connections, so that what a closed one still says is known
    /// for old news.
    generation: u64,
    connecting: bool,
    retry_at: Option<tokio::time::Instant>,
    /// It was given up on, for not reaching the server (`Unreachable`):
    /// tried every few minutes only, and at once when the network comes
    /// back or the window is looked at.
    unreachable: bool,
    /// When the last attempt began.
    tried_at: Option<tokio::time::Instant>,
    /// Attempts in a row that did not reach the server (`retry.rs`).
    failures: u32,
    /// What a moderator said when this connection was ended by a kick or a
    /// ban: it is not made again by itself.
    removed: Option<String>,
    /// The server refused a login that came without a name (none had been
    /// entered yet): the first name entered tries it again, as the web
    /// client's `start()` connects the servers only once there is one.
    refused_nameless: bool,
    /// When the connection that is up came up.
    up_at: Option<tokio::time::Instant>,
    /// Sends to this server under way on tasks of their own.
    outbox: Arc<std::sync::atomic::AtomicUsize>,
    /// Ends when the last of them has ended: the next one waits for it.
    last_sent: std::cell::Cell<Option<oneshot::Receiver<()>>>,
    /// Whether a join of a call on this server is under way.
    joining: bool,
    file_key: String,
    limits: Limits,
    /// Whether this server lists a feature (from `ready`).
    features: Vec<String>,
    /// Whether the server has a picture of this person.
    has_avatar: bool,
    /// Whether this person is a guest there (from `ready`): a guest's
    /// picture is not taken.
    guest: bool,
    /// Whether this person is a bot there: a bot has no picture of its own.
    bot: bool,
    /// What the server calls itself, once known.
    name: String,
    /// The key of the identity that goes to this server; empty for the
    /// first.
    who: String,
}

impl Conn {
    fn new(invite: Option<String>, claim: Option<String>, pin: Option<String>) -> Self {
        Self {
            invite,
            claim,
            pin,
            reached: false,
            handle: None,
            reader: None,
            generation: 0,
            connecting: false,
            retry_at: None,
            unreachable: false,
            tried_at: None,
            failures: 0,
            removed: None,
            refused_nameless: false,
            up_at: None,
            outbox: Default::default(),
            last_sent: Default::default(),
            joining: false,
            file_key: String::new(),
            limits: Limits::default(),
            features: Vec::new(),
            has_avatar: false,
            guest: false,
            bot: false,
            name: String::new(),
            who: String::new(),
        }
    }

    fn close(&mut self) {
        self.generation += 1;
        self.handle = None;
        self.connecting = false;
        // What is still on its way went to the connection that ends: the
        // next one's sends do not wait for it.
        self.last_sent.take();
        if let Some(reader) = self.reader.take() {
            reader.abort();
        }
    }

    fn has(&self, feature: &str) -> bool {
        self.features.iter().any(|f| f == feature)
    }

    /// Whether the server takes a picture of this person now: a guest's
    /// it does not, and lets them only take one away (`picture` false).
    fn takes(&self, feature: &str, picture: bool) -> bool {
        self.has(feature) && !(self.guest && picture)
    }
}

impl Drop for Conn {
    fn drop(&mut self) {
        self.close();
    }
}

/// A call as its join ended: the server, its connection, the channel.
type Joined = (Key, u64, String, Result<Call, Error>);

/// What the tasks of the connections say, with the server and connection
/// they speak for. Nearly every one is a frame, taken out at once: a box
/// would cost an allocation each (as in the core's `Event`).
#[allow(clippy::large_enum_variant)]
enum Net {
    Up(Box<Result<(Session, Ready), Error>>),
    Event(Event),
}

struct Track {
    source: Source,
    kind: TrackKind,
    /// Frames to a decoder of its own, for a screen's picture.
    decoder: Option<std::sync::mpsc::SyncSender<Coded>>,
    /// Whether a frame of it was lost before its decoder since the last
    /// one the decoder was given.
    gap: bool,
    /// Cleared when the track's pictures are no longer wanted: its
    /// decoder may still be at work on frames that were on their way.
    live: Arc<AtomicBool>,
    asked_keyframe: Option<Instant>,
    /// How much sound it may still have decoded on this thread.
    budget: AudioBudget,
}

/// How many milliseconds the pictures of a share wait before they go out,
/// as the call says it ([`Call::screen_behind`]): the call's own number,
/// another's once the share goes on in another call.
type Behind = Arc<std::sync::Mutex<Arc<std::sync::atomic::AtomicU32>>>;

/// With pictures waiting longer than this, a share makes no more of them:
/// they would be seen late, and the ones after them later still.
const SHARE_WAITS: u32 = 100;

/// The share of the screen: what runs is `schatter_share`'s, what it sends
/// of what the connection carries is decided here.
struct Share {
    /// `None` where its thread could not be started: then its failure is on
    /// its way.
    running: Option<schatter_share::Share>,
    /// What its failure names it by ([`Side::ShareFailed`]): a late one of
    /// an old share ends no newer one.
    token: Arc<()>,
    rate: Rate,
    /// How it is shared now, of `options` and of `rate`.
    how: How,
    /// The most its pictures may take, and how many a second were asked.
    ceiling: u32,
    fps: u32,
    /// What it looks at, and how: what a share has to be made again for.
    options: ShareOptions,
    /// How far behind the call it goes into is ([`Behind`]).
    behind: Behind,
    /// Someone looks at the small size of it.
    small: bool,
    /// The line carries that beside the large one.
    room: bool,
    /// Its owner is shown it. Its thread is told to stop and not waited for:
    /// what that still makes is not to put up again what was taken down.
    live: Arc<AtomicBool>,
}

impl Drop for Share {
    fn drop(&mut self) {
        self.live.store(false, Ordering::Relaxed);
    }
}

impl Share {
    /// Whether it can go on as a share with `options`: the same thing
    /// looked at, the same pointer and sound. The rest it is told, also
    /// which programs' sound it is.
    fn fits(&self, options: &ShareOptions) -> bool {
        (
            &self.options.target,
            self.options.pointer,
            self.options.sound,
        ) == (&options.target, options.pointer, options.sound)
    }

    /// Goes on with `options`, at a rate of their own.
    fn tune(&mut self, options: &ShareOptions, rate: Rate, ceiling: u32) {
        self.rate = rate;
        self.ceiling = ceiling;
        self.fps = options.fps.clamp(1, 60);
        self.how.max = options.max;
        self.how.card = options.gpu;
        self.how.motion = options.motion;
        let plan = self.rate.tick(Instant::now());
        self.steer(plan);
        self.hear(options);
        self.options = options.clone();
    }

    /// Sends what `plan` says from the next picture on.
    fn steer(&mut self, plan: Plan) {
        steer(&mut self.how, plan);
        self.share_out(plan.bitrate);
        self.tell();
    }

    fn tell(&self) {
        if let Some(running) = &self.running {
            running.set(self.how);
        }
    }

    /// Takes which programs are heard in it: its links follow, the share
    /// and its slots stay as they are.
    fn hear(&mut self, options: &ShareOptions) {
        self.options.programs = options.programs.clone();
        if let Some(running) = &self.running {
            running.hear(options.programs.clone());
        }
    }

    /// Whether `options` ask anything else of it than other programs to
    /// be heard.
    fn only_hears_otherwise(&self, options: &ShareOptions) -> bool {
        self.options.programs != options.programs
            && ShareOptions {
                programs: options.programs.clone(),
                ..self.options.clone()
            } == *options
    }

    /// The codec its pictures are sent in; whether that is another.
    fn encode_in(&mut self, codec: VideoCodec) -> bool {
        let codec = share_encodes(codec);
        let other = self.how.codec != codec;
        self.how.codec = codec;
        self.tell();
        other
    }

    fn whole_picture(&self) {
        if let Some(running) = &self.running {
            running.whole_picture();
        }
    }

    fn pause(&self, paused: bool) {
        self.live.store(!paused, Ordering::Relaxed);
        if let Some(running) = &self.running {
            running.pause(paused);
        }
    }
}

/// What a plan says of how a screen is shared.
fn steer(how: &mut How, plan: Plan) {
    how.bitrate = plan.bitrate;
    how.fps = plan.fps;
    how.scale = if plan.held {
        crate::rate::FLOOR_SCALE
    } else {
        (1, 1)
    };
}

/// The core's word for a codec, as the share's crate says it.
fn share_encodes(codec: VideoCodec) -> Codec {
    match codec {
        VideoCodec::Vp8 => Codec::Vp8,
        VideoCodec::H264 => Codec::H264,
    }
}

/// How long a share whose call broke waits for the next call before it
/// lets go of the screen.
const PARK_FOR: Duration = Duration::from_secs(45);

/// How much of what a server says to joins waits for their calls.
const EARLY: usize = 8;

/// Whether voice ended because someone decided it (`CLOSED_ON_PURPOSE` in the
/// web client): it is not joined again by itself then.
fn on_purpose(reason: &str) -> bool {
    [
        "left",
        "moved",
        "channel_deleted",
        "kicked",
        "banned",
        "timed_out",
        "no_access",
    ]
    .contains(&reason)
}

/// Why voice ended, as the web client says it (`CLOSED_ON_PURPOSE`,
/// `CLOSED_BY_FAULT`), and whether it is a fault: a call that ended on purpose
/// leaves a note, a fault a panel that says so. Nothing for what the person
/// did, and for a ban, which ends the whole connection and is said there.
fn closed_words(why: &str) -> Option<(String, bool)> {
    let (key, failed) = match why {
        "left" | "banned" => return None,
        "moved" => ("voice.closed.moved", false),
        "channel_deleted" => ("voice.closed.channelDeleted", false),
        "kicked" => ("voice.closed.kicked", false),
        "timed_out" => ("voice.closed.timedOut", false),
        "no_access" => ("voice.closed.noAccess", false),
        "timeout" => ("voice.err.connectFailed", true),
        "connection_lost" => ("voice.err.lost", true),
        "negotiation_failed" | "protocol_error" => ("voice.err.setup", true),
        "renegotiate" => ("voice.err.afresh", true),
        "server_error" => ("voice.err.server", true),
        // Anything else the server only gets the plain sentence for.
        _ => ("voice.err.ended", true),
    };
    Some((crate::ui::i18n::t(key), failed))
}

struct InCall {
    server: Key,
    call: Call,
    channel: String,
    connected: bool,
    connected_at: Option<Instant>,
    tracks: HashMap<TrackId, Track>,
    share: Option<Share>,
    /// There is a slot for this person's camera, what everyone who watches
    /// it can show, and what the offer listed first: as for the screen.
    camera: bool,
    camera_accepts: Codecs,
    camera_offered: Option<VideoCodec>,
    /// Which sizes of the screen and of the camera are looked at, as the
    /// server said last: before there is a slot, too.
    screen_wanted: Vec<Layer>,
    camera_wanted: Vec<Layer>,
    /// What the way to the server was last thought to carry.
    estimate: Option<u64>,
    /// The codecs this client sends (`SENDS`) that every viewer who could
    /// not show its share so far can show: all of them while nobody has
    /// had that trouble. Kept for the length of the call, as on the web.
    accepts: Codecs,
    /// Of the codecs this client sends, the one the server's offer listed
    /// first on the screen's line: what a share is sent in where the
    /// server does not rank codecs (no `codecs`), as a browser sends the
    /// first of the offer there.
    offered: Option<VideoCodec>,
    /// The sound card, held only while in a call: no microphone is open
    /// when nobody could hear it. (`None` only while it is being closed.)
    devices: Option<Devices>,
}

/// What the threads beside this one have to say.
enum Side {
    /// A file of the chat was fetched, checked and decoded (or not): the
    /// generation of the request it answers.
    FileDecoded(u64, String, Result<crate::film::Media, String>),
    /// An encoded frame of the microphone, and where in its time it lies
    /// (samples at 48 kHz).
    Voice(Vec<u8>, u64),
    /// An encoded picture of this screen, and what it is encoded in.
    Picture(VideoCodec, Vec<u8>),
    /// One of the small size, of the screen or of the camera.
    Small(Video, VideoCodec, Vec<u8>),
    /// An encoded frame of the screen's sound (20 ms, stereo).
    #[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
    ScreenSound(Vec<u8>),
    /// The same three of the camera, and a still of it.
    Filmed(VideoCodec, Vec<u8>),
    CameraSent(Second),
    Still(Vec<u8>),
    /// A share ended with an error; which one is told by its `stop`, so
    /// that one stopped before does not end the next.
    ShareFailed(Arc<()>, String),
    /// A picture of this track did not decode.
    NeedKeyframe(TrackId),
    /// What the share's thread did in the second that just ended.
    ShareSent(Second),
    /// An upload is ready to be begun: its file read and hashed.
    Prepared(u64, Box<Result<fetch::Prepared, String>>),
    /// Uploading one part (thumbnail or file) ended.
    PartDone(u64, Result<(), String>),
    /// A sound of the soundboard, decoded (or not), and how loud to play it.
    Sound(String, Result<Arc<Vec<f32>>, String>, f32),
    /// One of our ephemeral messages could not be sent, and why.
    EphFailed(Key, String, String),
}

/// An upload, from the file chosen to its place in a message.
struct Sending {
    upload: Upload,
    prepared: Option<fetch::Prepared>,
    /// The ids of the transfer of the thumbnail and of the file.
    thumb: Option<(String, String)>,
    file: Option<(String, String)>,
    /// Which part is under way: 0 waiting, 1 the thumbnail, 2 the file.
    part: u8,
    cancel: Arc<AtomicBool>,
    /// Since when a ticket for the part under way is waited for; `None`
    /// once it came.
    asked_at: Option<Instant>,
}

impl Sending {
    /// Whether this upload goes to `server` and waits for the ticket of
    /// the transfer `id`, which is the one of the part under way.
    fn awaits(&self, server: &Key, id: &str) -> bool {
        let under_way = match self.part {
            1 => &self.thumb,
            2 => &self.file,
            _ => &None,
        };
        self.asked_at.is_some()
            && self.upload.server == *server
            && under_way
                .as_ref()
                .is_some_and(|(transfer, _)| transfer == id)
    }
}

/// One of this person's identities, as its servers are given it: the
/// key and name, the picture, and the one behind its card.
struct Own {
    identity: Identity,
    /// The picture, as it goes to servers (base64).
    avatar: Option<String>,
    /// The picture behind the card (base64, and its SHA-256), or none;
    /// `None` while nothing was decided here, and what servers hold is
    /// left as it is (`cardDecided` of the web client).
    card: Option<Option<(String, String)>>,
}

impl Own {
    fn kept(store: &Store, identity: Identity, first: bool) -> Self {
        let id = (!first).then(|| identity.id().to_owned());
        Self {
            avatar: store.avatar(id.as_deref()).map(|data| base64(&data)),
            card: store
                .card(id.as_deref())
                .map(|kept| kept.map(|data| card_of(&data))),
            identity,
        }
    }
}

struct Worker {
    /// The identity kept first (`identity.json`): it goes to every server
    /// no other was chosen for.
    first: Own,
    /// The others (`identities/`), at most [`crate::store::MAX_IDENTITIES`].
    others: Vec<Own>,
    store: Arc<Store>,
    stage: Stage,
    trace: bool,
    updates: mpsc::Sender<Update>,
    /// What had to be told while the window was not taking anything.
    untold: std::cell::RefCell<std::collections::VecDeque<Update>>,
    conns: BTreeMap<Key, Conn>,
    net_tx: mpsc::Sender<(Key, u64, Net)>,
    net_rx: mpsc::Receiver<(Key, u64, Net)>,
    /// Calls joined on tasks of their own (see `join`), with the server,
    /// its connection and the channel they are in.
    joined_tx: mpsc::Sender<Joined>,
    joined_rx: mpsc::Receiver<Joined>,
    call: Option<InCall>,
    /// The voice channel to be in, across reconnects.
    want_voice: Option<(Key, String)>,
    /// How long ago the call was last known to be up, and what servers were
    /// told of the calls joined here.
    life: Lifeline,
    calls: OwnCalls,
    /// What a server said to a join whose call is not handed over yet, with
    /// which server: looked at with the call (`joined`).
    early: Vec<(Key, Frame)>,
    muted: bool,
    deafened: bool,
    push_to_talk: bool,
    talk_held: bool,
    /// When the key was last said to be held while another program is in
    /// front; `None` once it is let go.
    talk_elsewhere: Option<Instant>,
    want_share: bool,
    /// Until when a screen that is wanted waits for its slots: a server that
    /// has none for it now, or a call that comes back later, does not have
    /// the screen looked at out of the blue.
    share_waits: Option<tokio::time::Instant>,
    /// The camera, while it runs; whether others are to see it, whether
    /// its owner looks at it, whether its end was asked for here, and until
    /// when it waits for a slot. Who turns it off is `camera_settles`.
    camera: Option<camera::Lens>,
    camera_options: CameraOptions,
    want_camera: bool,
    looking: bool,
    camera_stopping: Option<Instant>,
    camera_waits: Option<tokio::time::Instant>,
    /// When a still of whom was last read.
    stills_read: HashMap<String, Instant>,
    /// In which sizes the pictures that are watched come.
    sizes: schatter_core::layers::Sizes,
    /// Whether the server was asked to end the screen and has not said
    /// yet that it did.
    share_stopping: bool,
    /// When to join voice again after it broke, and how often that was
    /// tried in a row.
    rejoin_at: Option<tokio::time::Instant>,
    /// A share whose call ended while it was still wanted, kept for the
    /// call that follows (`share_waits`): a call made again goes on with
    /// what was shared, and under Wayland nobody is asked a second time.
    parked: Option<Share>,
    voice_tries: u32,
    unread: u32,
    mixer: Mixer,
    side_tx: mpsc::Sender<Side>,
    side_rx: mpsc::Receiver<Side>,
    traced: Instant,
    pictures_sent: u64,
    /// The voice gate's settings, read by the thread that captures with
    /// every frame; and whether it hears this person speak, as it last
    /// said, and as the window was last told.
    gate: Arc<AtomicU32>,
    speaking: Arc<AtomicBool>,
    told_speaking: bool,
    /// How many threads decode screens, the ones of tracks that have
    /// ended and are not done yet among them.
    decoders: Arc<AtomicUsize>,
    fetcher: Fetcher,
    downloads: Downloads,
    picture_tx: mpsc::UnboundedSender<(Wanted, Option<fetch::Picture>)>,
    picture_rx: mpsc::UnboundedReceiver<(Wanted, Option<fetch::Picture>)>,
    sending: BTreeMap<u64, Sending>,
    /// Ephemeral files on their way in (with what they will hold and who
    /// sent them), and out.
    eph_in: HashMap<(Key, String), (Incoming, u64, String)>,
    /// Whom nothing is written to in the clear any more, for every session
    /// ([`Store::pins`]).
    pins: schatter_core::Pins,
    /// What this program is in encrypted channels, and its keys there: one
    /// for the whole program, for every connection ([`Store::devices`]).
    devices: schatter_core::Devices,
    eph_held: u64,
    eph_out: HashMap<(Key, String), EphOut>,
    /// A picture for the card is being made: one at a time.
    card_making: Arc<AtomicBool>,
    /// How loud each voice is played, and the sound of each screen.
    volumes: BTreeMap<String, f32>,
    screen_volumes: BTreeMap<String, f32>,
    /// Whether the microphone is meant to be open; read by the capture.
    mic_on: Arc<AtomicBool>,
    /// The sound of the soundboard still to be sent, mono at 48 kHz.
    board: Arc<std::sync::Mutex<std::collections::VecDeque<f32>>>,
    /// Sounds of the soundboard decoded already, by file, newest last.
    decoded: Vec<(String, Arc<Vec<f32>>)>,
    board_was_playing: bool,
    /// Which sound plays, to stop it when it is asked for again.
    playing: Option<String>,
    /// How loud the soundboard is, as `f32` bits: read where the sound is
    /// mixed in, so that a change reaches what plays.
    board_volume: Arc<AtomicU32>,
    /// Whether the server passes on nothing of this person in the call.
    silenced: bool,
    /// Whether the sharer was told, in this share, that a viewer can show
    /// nothing it could be sent in.
    no_codec_told: bool,
    /// The graphics card was left while the settings asked for it
    /// (`schatter_video::hardware_left`), and the sharer was told.
    card_left_told: bool,
    /// The files of the chat that play (each on its own thread), how many
    /// requests for one are under way (at most [`FILES_UNDER_WAY`]), and
    /// those wanted that are not there yet: the number of each request and
    /// the file's id (at most [`schatter_audio::FILES`]).
    players: crate::film::Players,
    file_tasks: Arc<AtomicUsize>,
    file_gen: u64,
    files_asked: Vec<(u64, String)>,
    share_options: ShareOptions,
    /// Playback for tones outside a call, and since when it is quiet.
    playback: Option<(Devices, Option<Instant>)>,
    /// The microphone's level now (dBFS, as the bits of an f32), written
    /// by the capture; whether what is captured is played here too; the
    /// devices of a test of the microphone; whether the window was told
    /// of a level.
    mic_db: Arc<AtomicU32>,
    mic_open: Arc<AtomicBool>,
    echo: bool,
    monitor: Arc<AtomicBool>,
    test: Option<Devices>,
    told_mic: bool,
    table: Option<AtTable>,
    sealed_tx: mpsc::Sender<(String, Vec<u8>)>,
    sealed_rx: mpsc::Receiver<(String, Vec<u8>)>,
    /// A game's sounds, made the first time one is asked for, and how many
    /// were played (each the next variant of its kind).
    bank: Option<Bank>,
    game_sounds: usize,
}

/// The level of a frame in dBFS (RMS), at least -100.
fn frame_db(pcm: &[f32]) -> f32 {
    if pcm.is_empty() {
        return -100.0;
    }
    let power = pcm
        .iter()
        .map(|s| if s.is_finite() { s * s } else { 0.0 })
        .sum::<f32>()
        / pcm.len() as f32;
    (10.0 * power.max(1e-10).log10()).max(-100.0)
}

async fn next_voice(call: &mut Option<InCall>) -> Option<VoiceEvent> {
    match call {
        Some(call) => call.call.next().await,
        None => std::future::pending().await,
    }
}

async fn until(at: Option<tokio::time::Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

fn track_key(track: TrackId) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    track.hash(&mut hasher);
    hasher.finish()
}

fn base64(data: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(data)
}

/// A picture behind a card as it goes to servers, and as a server names it.
fn card_of(data: &[u8]) -> (String, String) {
    (base64(data), fetch::sha256_hex(data))
}

/// Whether a server that said who we are has to be told of our card: it
/// takes cards, something was decided here, and what it holds is not that
/// (`syncCard`).
fn card_owed(decided: Option<&Option<(String, String)>>, takes: bool, held: Option<&str>) -> bool {
    let Some(decided) = decided else {
        return false;
    };
    takes && decided.as_ref().map(|(_, hash)| hash.as_str()) != held
}

impl Worker {
    fn new(
        identity: Identity,
        store: Arc<Store>,
        stage: Stage,
        player: crate::film::Players,
        gate: Settings,
        trace: bool,
        updates: mpsc::Sender<Update>,
    ) -> Self {
        // Media from the threads beside this one: a few frames may wait,
        // more are dropped where they are made.
        let (side_tx, side_rx) = mpsc::channel(16);
        let (sealed_tx, sealed_rx) = mpsc::channel(SEALED);
        let (net_tx, net_rx) = mpsc::channel(64);
        // A join is under way on a server at most once at a time, and
        // servers are at most `MAX_LIST`.
        let (joined_tx, joined_rx) = mpsc::channel(MAX_LIST);
        let (picture_tx, picture_rx) = mpsc::unbounded_channel();
        let others = store
            .identities()
            .into_iter()
            .filter(|other| other.id() != identity.id())
            .map(|other| Own::kept(&store, other, false))
            .collect();
        let first = Own::kept(&store, identity, true);
        let prefs = store.prefs();
        let pins = store.pins();
        let devices = store.devices();
        schatter_audio::choose(&prefs.input_device, &prefs.output_device);
        Self {
            first,
            others,
            store,
            stage,
            trace,
            updates,
            untold: Default::default(),
            conns: BTreeMap::new(),
            net_tx,
            net_rx,
            joined_tx,
            joined_rx,
            call: None,
            want_voice: None,
            muted: false,
            deafened: false,
            push_to_talk: false,
            talk_held: false,
            talk_elsewhere: None,
            life: Lifeline::new(lifeline::now()),
            calls: OwnCalls::default(),
            early: Vec::new(),
            want_share: false,
            share_waits: None,
            camera: None,
            camera_options: CameraOptions::default(),
            want_camera: false,
            looking: false,
            camera_stopping: None,
            camera_waits: None,
            stills_read: HashMap::new(),
            sizes: Default::default(),
            share_stopping: false,
            rejoin_at: None,
            parked: None,
            voice_tries: 0,
            unread: 0,
            mixer: Mixer::new(),
            side_tx,
            side_rx,
            traced: Instant::now(),
            pictures_sent: 0,
            gate: Arc::new(AtomicU32::new(gate.pack())),
            speaking: Arc::new(AtomicBool::new(false)),
            told_speaking: false,
            decoders: Arc::default(),
            fetcher: Fetcher::default(),
            downloads: Downloads::default(),
            picture_tx,
            picture_rx,
            sending: BTreeMap::new(),
            eph_in: HashMap::new(),
            pins,
            devices,
            eph_held: 0,
            eph_out: HashMap::new(),
            card_making: Arc::new(AtomicBool::new(false)),
            echo: prefs.echo_cancellation,
            volumes: prefs.volumes,
            screen_volumes: prefs.screen_volumes,
            mic_on: Arc::new(AtomicBool::new(false)),
            board: Default::default(),
            decoded: Vec::new(),
            players: player,
            file_tasks: Arc::new(AtomicUsize::new(0)),
            file_gen: 0,
            files_asked: Vec::new(),
            board_was_playing: false,
            playing: None,
            board_volume: Arc::new(AtomicU32::new(1.0f32.to_bits())),
            silenced: false,
            no_codec_told: false,
            card_left_told: false,
            share_options: ShareOptions::default(),
            playback: None,
            mic_db: Arc::new(AtomicU32::new((-100f32).to_bits())),
            mic_open: Arc::new(AtomicBool::new(false)),
            monitor: Arc::new(AtomicBool::new(false)),
            test: None,
            told_mic: false,
            table: None,
            sealed_tx,
            sealed_rx,
            bank: None,
            game_sounds: 0,
        }
    }

    /// Tells the window something of this side's own making. If the
    /// window takes nothing right now it is kept for later, except how
    /// loud the voices are, which is old news by then.
    /// Tells the window of one's own picture (or the one behind one's
    /// card) as it is kept: decoded off this thread, within the bounds of
    /// any other picture, as large as the profile draws it.
    fn show_own(&self, who: &str, card: bool, data: Option<Vec<u8>>) {
        let updates = self.updates.clone();
        let who = who.to_owned();
        tokio::spawn(async move {
            let picture = match data {
                Some(data) => tokio::task::spawn_blocking(move || {
                    fetch::decode_for(&data, if card { (640, 640) } else { (160, 160) }, false)
                })
                .await
                .ok()
                .flatten(),
                None => None,
            };
            let _ = updates.send(Update::Own { who, card, picture }).await;
        });
    }

    /// The identity whose key is `id`; the first for any other.
    fn own(&self, id: &str) -> &Own {
        self.chosen(id).unwrap_or(&self.first)
    }

    /// The identity `who` ([`Conn::who`]) says: the first where it is
    /// empty, `None` where it is not here (its file did not open).
    fn chosen(&self, who: &str) -> Option<&Own> {
        std::iter::once(&self.first)
            .chain(&self.others)
            .find(|o| who.is_empty() || o.identity.id() == who)
    }

    fn own_mut(&mut self, id: &str) -> &mut Own {
        match self.others.iter().position(|o| o.identity.id() == id) {
            Some(at) => &mut self.others[at],
            None => &mut self.first,
        }
    }

    /// The identity that goes to `server`.
    fn own_on(&self, server: &str) -> &Own {
        self.own(self.conns.get(server).map_or("", |c| c.who.as_str()))
    }

    /// Whether `id` is the key of one of one's identities.
    fn is_self(&self, id: &str) -> bool {
        self.first.identity.id() == id || self.others.iter().any(|o| o.identity.id() == id)
    }

    /// The servers `who` goes to.
    fn servers_of(&self, who: &str) -> Vec<Key> {
        self.conns
            .iter()
            .filter(|(_, c)| self.chosen(&c.who).is_some_and(|o| o.identity.id() == who))
            .map(|(k, _)| k.clone())
            .collect()
    }

    /// Tells the window of one's identities and their servers.
    fn tell_selves(&self) {
        let selves = std::iter::once(&self.first)
            .chain(&self.others)
            .map(|o| SelfView {
                id: o.identity.id().to_owned(),
                name: o.identity.name.clone(),
                servers: self.servers_of(o.identity.id()),
            })
            .collect();
        self.tell(Update::Selves(selves));
    }

    /// Connects to `server` again from the start, as whoever goes there
    /// now.
    fn reconnect(&mut self, server: &str) {
        if let Some(conn) = self.conns.get_mut(server) {
            conn.close();
            conn.reached = false;
            conn.failures = 0;
            conn.removed = None;
            conn.has_avatar = false;
        }
        self.connect(server);
    }

    /// Deletes what an identity could read in encrypted channels, on every
    /// server there is something of, in the list or not. Only where the person
    /// forgets that identity ([`Cmd::RemoveIdentity`]): never because one is
    /// missing or did not open.
    async fn forget_devices(&self, who: &str) {
        for server in self.store.channel_servers() {
            if let Err(e) = self.devices.forget(&server, who).await {
                self.tell(Update::Notice(e.to_string()));
            }
        }
    }

    fn tell(&self, update: Update) {
        use mpsc::error::TrySendError;
        let mut untold = self.untold.borrow_mut();
        if !untold.is_empty() {
            untold.push_back(update);
        } else if let Err(TrySendError::Full(update)) = self.updates.try_send(update) {
            untold.push_back(update);
        }
        untold.retain(|u| !matches!(u, Update::Levels(_) | Update::Mic(Some(_))));
        // These are statuses and notices, a handful per thing that
        // happens. Should they pile up all the same, the oldest notices
        // go first: what changes what the window holds (a status, an
        // upload done, a picture come) is bounded by what is under way
        // (servers, uploads, fetches) and is kept, up to an end of its own.
        let mut over = untold.len().saturating_sub(UNTOLD);
        if over > 0 {
            untold.retain(|u| {
                let drop = over > 0 && matches!(u, Update::Notice(_) | Update::EphGot { .. });
                over -= usize::from(drop);
                !drop
            });
        }
        let over = untold.len().saturating_sub(UNTOLD_KEPT);
        untold.drain(..over);
    }

    /// Passes on a frame of a server, waiting for the window to have
    /// room: this is where a flood is made to wait.
    async fn pass(&mut self, server: Key, frame: Frame) {
        let untold: Vec<Update> = self.untold.borrow_mut().drain(..).collect();
        for update in untold {
            let _ = self.updates.send(update).await;
        }
        let _ = self
            .updates
            .send(Update::Frame {
                server,
                frame: Box::new(frame),
            })
            .await;
    }

    fn trace(&self, line: impl FnOnce() -> String) {
        if self.trace {
            println!("TRACE {}", line());
        }
    }

    fn status(&self, server: &str, status: ConnStatus) {
        self.tell(Update::Status {
            server: server.to_owned(),
            status,
        });
    }

    fn handle(&self, server: &str) -> Option<Handle> {
        self.conns.get(server)?.handle.clone()
    }

    /// Sends to one server on a task of its own: a server that stops
    /// reading fills its own queue and holds up what goes to it, never
    /// this thread, every other server and the call with it. They go in
    /// the order they were made: each waits for the one before it to end,
    /// so that what takes a while (leaving a call) still comes before what
    /// is asked next, as it did when this thread waited for it. `false`
    /// (nothing sent, `send` dropped): not connected, or [`OUTBOX`] sends
    /// wait for it.
    fn send_to<F, Fut>(&self, server: &str, send: F) -> bool
    where
        F: FnOnce(Handle) -> Fut,
        Fut: std::future::Future<Output = ()> + Send + 'static,
    {
        let Some(conn) = self.conns.get(server) else {
            return false;
        };
        let Some(handle) = conn.handle.clone() else {
            return false;
        };
        let outbox = conn.outbox.clone();
        if outbox
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| {
                (n < OUTBOX).then_some(n + 1)
            })
            .is_err()
        {
            return false;
        }
        let (done, next) = oneshot::channel::<()>();
        let before = conn.last_sent.replace(Some(next));
        let sending = send(handle);
        tokio::spawn(async move {
            // Ended, or gone with its task: either way it is this one's turn.
            if let Some(before) = before {
                let _ = before.await;
            }
            sending.await;
            outbox.fetch_sub(1, Ordering::SeqCst);
            drop(done);
        });
        true
    }

    async fn run(mut self, mut cmds: mpsc::UnboundedReceiver<Cmd>) {
        // What is kept of servers cannot be read: no server is gone to,
        // and the person is told why rather than shown an empty rail.
        if let Err(why) = self.store.servers_readable() {
            self.tell(Update::Notice(why));
        }
        // One's own pictures, as they are kept, for the profile.
        let first = self.first.identity.id().to_owned();
        self.show_own(&first, false, self.store.avatar(None));
        self.show_own(&first, true, self.store.card(None).flatten());
        let others: Vec<String> = self
            .others
            .iter()
            .map(|o| o.identity.id().to_owned())
            .collect();
        for id in others {
            self.show_own(&id, false, self.store.avatar(Some(&id)));
            self.show_own(&id, true, self.store.card(Some(&id)).flatten());
        }
        // Every server in the rail, at once.
        for (address, _) in self.store.list() {
            self.add(&address, None, None, None).await;
        }
        self.tell_selves();
        let mut levels = tokio::time::interval(Duration::from_millis(200));
        levels.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut looking = tokio::time::interval(crate::online::EVERY);
        looking.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut route = crate::online::Watch::new(crate::online::route());
        loop {
            let retry = self.conns.values().filter_map(|c| c.retry_at).min();
            tokio::select! {
                cmd = cmds.recv() => match cmd {
                    Some(cmd) => self.command(cmd).await,
                    // The window is gone.
                    None => break,
                },
                Some((server, generation, net)) = self.net_rx.recv() => {
                    self.net(server, generation, net).await;
                }
                Some(joined) = self.joined_rx.recv() => self.joined(joined).await,
                event = next_voice(&mut self.call) => self.voice_event(event).await,
                Some(side) = self.side_rx.recv() => self.side(side).await,
                Some((table, sealed)) = self.sealed_rx.recv() => self.sealed(table, sealed).await,
                Some((wanted, picture)) = self.picture_rx.recv() => {
                    self.tell(Update::Picture { wanted, picture });
                }
                _ = until(retry) => {
                    let now = tokio::time::Instant::now();
                    let due: Vec<Key> = self
                        .conns
                        .iter()
                        .filter(|(_, c)| c.retry_at.is_some_and(|at| at <= now))
                        .map(|(k, _)| k.clone())
                        .collect();
                    for server in due {
                        self.connect(&server);
                    }
                }
                _ = until(self.share_waits) => self.share_waited(),
                _ = until(self.camera_waits) => self.camera_waited(),
                _ = until(self.rejoin_at) => {
                    self.rejoin_at = None;
                    self.still_there(lifeline::now());
                    self.join().await;
                }
                _ = levels.tick() => {
                    self.levels();
                    self.still_there(lifeline::now());
                    self.tend();
                    self.elsewhere_due();
                }
                _ = looking.tick() => {
                    if route.back(crate::online::route()) {
                        self.network_back();
                    }
                }
                _ = tick.tick() => {
                    self.uploads_due();
                    self.playback_due();
                }
            }
        }
        let left = self.call.as_ref().map(|c| c.server.clone());
        self.end_call().await;
        // The leaving of the call, on its way to the server with whatever
        // went there before it, would end with this thread: it has a few
        // seconds.
        let deadline = Instant::now() + LAST_SENDS;
        while Instant::now() < deadline
            && left
                .as_ref()
                .and_then(|server| self.conns.get(server))
                .is_some_and(|c| c.outbox.load(Ordering::SeqCst) > 0)
        {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// Puts a server into the rail of this run and connects to it.
    async fn add(
        &mut self,
        address: &str,
        invite: Option<String>,
        claim: Option<String>,
        who: Option<String>,
    ) {
        let address = match crate::store::canonical(address) {
            Ok(address) => address,
            Err(why) => {
                // One kept before the rule that refuses it, or handed over
                // at the start: it is said why, not left as if on its way.
                self.status(
                    address,
                    ConnStatus::Failed {
                        why,
                        changed: false,
                    },
                );
                return;
            }
        };
        if !self.conns.contains_key(&address) && self.conns.len() >= MAX_LIST {
            self.tell(Update::Notice(
                "There are as many servers as there can be.".into(),
            ));
            return;
        }
        // The key this server had before. If what is kept cannot be read,
        // no server is taken on trust instead.
        let pin = match self.store.pin(&address) {
            Ok(pin) => pin,
            Err(why) => {
                self.status(
                    &address,
                    ConnStatus::Failed {
                        why,
                        changed: false,
                    },
                );
                return;
            }
        };
        // Who goes: the one asked for, else the one chosen before, else
        // the first. The one chosen before may not be here now: then
        // nobody goes (`connect`).
        let who = who
            .filter(|id| self.is_self(id))
            .or_else(|| self.store.identity_for(&address))
            .unwrap_or_default();
        let first = who.is_empty() || who == self.first.identity.id();
        let stored = if first { "" } else { who.as_str() };
        // A call there is the other's: they leave it before they go.
        if self.conns.get(&address).is_some_and(|c| c.who != stored) {
            self.voice_ends_on(std::slice::from_ref(&address)).await;
        }
        let conn = self
            .conns
            .entry(address.clone())
            .or_insert_with(|| Conn::new(None, None, pin));
        let who = if first { String::new() } else { who };
        // Another goes than went: connected to again from the start.
        if conn.who != who {
            conn.who = who;
            conn.connecting = false;
            conn.reached = false;
            conn.has_avatar = false;
        }
        conn.invite = invite
            .filter(|s| !s.trim().is_empty())
            .or(conn.invite.take());
        conn.claim = claim.filter(|s| !s.trim().is_empty()).or(conn.claim.take());
        conn.failures = 0;
        conn.removed = None;
        self.connect(&address);
    }

    /// The network is back: the servers that were given up on for not
    /// being reached get another try, with the count started over, as the
    /// web client does when the browser is online again. A server that
    /// refused (kicked, banned, another key) is not tried: that is not the
    /// network's doing.
    fn network_back(&mut self) {
        let given_up: Vec<Key> = self
            .conns
            .iter()
            .filter(|(_, c)| c.unreachable)
            .map(|(k, _)| k.clone())
            .collect();
        for server in given_up {
            self.trace(|| format!("network back, trying {server}"));
            if let Some(conn) = self.conns.get_mut(&server) {
                conn.failures = 0;
                conn.connecting = false;
            }
            self.connect(&server);
        }
    }

    /// Whoever comes back to the window sees soon whether a server that
    /// was given up on is there again (`lookAgain`): one attempt at once,
    /// unless the last one was only just made.
    fn look_again(&mut self) {
        let recent = Duration::from_millis(crate::retry::MOST_MS);
        let given_up: Vec<Key> = self
            .conns
            .iter()
            .filter(|(_, c)| c.unreachable && c.tried_at.is_none_or(|at| at.elapsed() >= recent))
            .map(|(k, _)| k.clone())
            .collect();
        for server in given_up {
            self.trace(|| format!("looked at, trying {server}"));
            self.connect(&server);
        }
    }

    /// Connects to a server, in a task of its own: one that is slow to
    /// answer holds up nobody else.
    fn connect(&mut self, server: &str) {
        let Some(conn) = self.conns.get(server) else {
            return;
        };
        let identity = self.chosen(&conn.who).map(|o| o.identity.clone());
        let Some(conn) = self.conns.get_mut(server) else {
            return;
        };
        conn.retry_at = None;
        conn.unreachable = false;
        // Never another in its place: that would tell the server whose
        // both are.
        let Some(identity) = identity else {
            conn.close();
            conn.connecting = false;
            let why = crate::ui::i18n::t("native.identity.chosenNotOpened");
            let changed = false;
            self.status(server, ConnStatus::Failed { why, changed });
            return;
        };
        if conn.connecting {
            return;
        }
        conn.close();
        conn.connecting = true;
        conn.tried_at = Some(tokio::time::Instant::now());
        conn.refused_nameless = false;
        let generation = conn.generation;
        let reached = conn.reached;
        let mut options = Options::new(server);
        options.invite = conn.invite.clone();
        options.claim = conn.claim.clone();
        options.expect_server = conn.pin.clone();
        options.pins = self.pins.clone();
        options.devices = Some(self.devices.clone());
        let tx = self.net_tx.clone();
        let key = server.to_owned();
        tokio::spawn(async move {
            let up = Session::connect(&identity, &options).await;
            let _ = tx.send((key, generation, Net::Up(Box::new(up)))).await;
        });
        self.status(
            server,
            if reached {
                ConnStatus::Reconnecting
            } else {
                ConnStatus::Connecting
            },
        );
    }

    /// An attempt did not reach the server, or a connection ended: it is
    /// tried again after the web client's wait (1, 2, 4 … 30 seconds, a
    /// little more or less, so that many clients a server lost do not all
    /// come back in the same second). After eight in a row the person is
    /// told, a call in it ends, and it is tried every few minutes.
    fn retry_later(&mut self, server: &str) {
        let Some(conn) = self.conns.get_mut(server) else {
            return;
        };
        conn.failures = (conn.failures + 1).min(crate::retry::LIMIT);
        let tries = conn.failures + 1;
        match crate::retry::next(conn.failures, rand_unit()) {
            Some(wait) => {
                conn.retry_at = Some(tokio::time::Instant::now() + wait.mul_f64(retry_scale()));
                self.status(server, ConnStatus::Offline { tries });
            }
            None => {
                let wait = crate::retry::slow(rand_unit()).mul_f64(retry_scale());
                conn.retry_at = Some(tokio::time::Instant::now() + wait);
                conn.unreachable = true;
                self.status(server, ConnStatus::Unreachable);
                self.gave_up(server);
            }
        }
    }

    /// The connection to a server will not come back soon: a call on
    /// it ends, and says so (`voice.closed.gaveUp`, as the web client does
    /// when a connection gives up while it was in a call).
    fn gave_up(&mut self, server: &str) {
        if !self.want_voice.as_ref().is_some_and(|(s, _)| s == server) {
            return;
        }
        let name = crate::ui::cut(
            &self
                .conns
                .get(server)
                .map(|c| c.name.clone())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| server.to_owned()),
            64,
        );
        self.forget_voice();
        self.voice_error(
            crate::ui::i18n::tp("voice.closed.gaveUp", &[("server", &name)]),
            false,
        );
        self.voice_status();
    }

    async fn net(&mut self, server: Key, generation: u64, net: Net) {
        let current = self
            .conns
            .get(&server)
            .is_some_and(|c| c.generation == generation);
        if !current {
            // From a connection that was closed or a server that was
            // taken out: dropping the session closes it.
            return;
        }
        match net {
            Net::Up(up) => match *up {
                Ok((session, ready)) => self.up(server, session, ready).await,
                Err(e) => self.refused(server, e),
            },
            Net::Event(event) => self.event(server, event).await,
        }
    }

    /// The pictures of this person go where they are not yet, as the web
    /// client sends them: `held` is what the server has, an avatar or
    /// none, and which picture behind the card.
    fn bring_pictures(&self, server: &str, held: &(bool, Option<String>)) {
        let Some(conn) = self.conns.get(server) else {
            return;
        };
        let own = self.own_on(server);
        if !held.0 && !conn.bot && own.avatar.is_some() && conn.takes("avatar", true) {
            let data = own.avatar.clone();
            self.send_to(server, |handle| async move {
                let _ = handle.request(Request::SetAvatar { data }).await;
            });
        }
        let picture = own.card.as_ref().is_some_and(Option::is_some);
        let takes = conn.takes("card", picture);
        if card_owed(own.card.as_ref(), takes, held.1.as_deref()) {
            let data = own.card.clone().flatten().map(|(data, _)| data);
            self.trace(|| "card sent".into());
            self.send_to(server, |handle| async move {
                let _ = handle.request(Request::SetCard { data }).await;
            });
        }
    }

    async fn up(&mut self, server: Key, mut session: Session, ready: Ready) {
        let saved = Saved {
            address: server.clone(),
            server_id: session.server_id().to_owned(),
            name: crate::store::saved_name(&ready.server.name),
        };
        if let Err(e) = self.store.save_server(&saved) {
            self.tell(Update::Notice(e));
        }
        let Some(conn) = self.conns.get_mut(&server) else {
            return;
        };
        // From here on it is this server or none, and the invite has done
        // its work.
        conn.pin = Some(saved.server_id);
        conn.invite = None;
        conn.claim = None;
        conn.reached = true;
        conn.connecting = false;
        conn.removed = None;
        // The wait before the next try is not shortened yet: only once
        // this connection has stayed up a while (see `lost`).
        conn.up_at = Some(tokio::time::Instant::now());
        conn.file_key = ready.file_key.clone();
        conn.limits = ready.server.limits;
        conn.features = ready.server.features.clone();
        conn.has_avatar = ready.me.avatar.is_some();
        conn.guest = ready.server.is_guest(ready.me.role);
        conn.bot = ready.me.bot;
        conn.name = crate::store::saved_name(&ready.server.name);
        conn.handle = Some(session.handle());
        let tx = self.net_tx.clone();
        let (key, generation) = (server.clone(), conn.generation);
        conn.reader = Some(tokio::spawn(async move {
            while let Some(event) = session.next().await {
                let closed = matches!(event, Event::Closed(_));
                if tx
                    .send((key.clone(), generation, Net::Event(event)))
                    .await
                    .is_err()
                    || closed
                {
                    break;
                }
            }
        }));
        let held = (ready.me.avatar.is_some(), ready.me.card.clone());
        self.trace(|| format!("online {}", ready.server.name));
        let elsewhere = self.calls.elsewhere(&ready);
        self.tell(Update::Online {
            server: server.clone(),
            ready: Box::new(ready),
        });
        self.status(&server, ConnStatus::Online);
        self.bring_pictures(&server, &held);
        if self.want_voice.as_ref().is_some_and(|(s, _)| *s == server) && self.call.is_none() {
            self.still_there(lifeline::now());
            // Whoever went on talking on another device is not thrown out
            // of it by this one coming back; who joins here by hand is.
            if elsewhere {
                self.stay_out("voice.closed.elsewhere");
            }
            self.join().await;
        }
        self.voice_status();
    }

    /// A connection could not be made.
    fn refused(&mut self, server: Key, e: Error) {
        let nameless = self.own_on(&server).identity.name.trim().is_empty();
        let Some(conn) = self.conns.get_mut(&server) else {
            return;
        };
        conn.connecting = false;
        // What the web client does with what it was told at the login
        // (`server.svelte.ts`): the network, a server that says nothing
        // sensible and one that is too busy are waited for; the rest ends it.
        let lost = matches!(
            e,
            Error::Network(_) | Error::Timeout(_) | Error::Closed | Error::Protocol(_)
        ) && !mismatch(&e)
            || matches!(&e, Error::Refused { code, .. } if code == "rate_limited");
        if lost {
            // It was there before, or may come: it is tried again.
            self.trace(|| format!("unreached {e}"));
            self.retry_later(&server);
            return;
        }
        // A claim is tried once.
        conn.claim = None;
        // Refused by a server that was given no name: the first name
        // entered tries it again (`Cmd::SetName`). Not one that proved
        // another key, which only the person's word lets in.
        conn.refused_nameless = nameless
            && matches!(&e, Error::Refused { .. })
            && !matches!(&e, Error::ServerChanged { .. });
        // An invite that was given and is not taken is invalid; one that was
        // not given is asked for.
        let invite_given = conn.invite.take().is_some();
        self.trace(|| format!("failed {e}"));
        // As the web client says it: waiting would never end.
        self.gave_up(&server);
        let status = match &e {
            Error::Refused { code, .. } if code == "invite_required" => ConnStatus::NeedsInvite {
                invalid: invite_given,
            },
            Error::ServerChanged { .. } => ConnStatus::Failed {
                why: why_failed(&e),
                changed: true,
            },
            _ => ConnStatus::Failed {
                why: why_failed(&e),
                changed: false,
            },
        };
        self.status(&server, status);
    }

    async fn event(&mut self, server: Key, event: Event) {
        match event {
            Event::Frame(frame) => {
                // What is said of a call that was just joined may be read
                // before the call itself: that is taken first, or, if it is
                // not handed over yet, what was said is kept for it.
                let of_a_call = matches!(
                    &frame,
                    Frame::VoiceAnswer { .. }
                        | Frame::VoiceOffer { .. }
                        | Frame::VoiceClosed { .. }
                ) || matches!(&frame, Frame::Error { reference, .. }
                        if reference.as_deref() == Some("voice_join"));
                if of_a_call
                    && self.conns.get(&server).is_some_and(|c| c.joining)
                    && let Ok(joined) = self.joined_rx.try_recv()
                {
                    self.joined(joined).await;
                }
                if let Frame::VoiceClosed { reason, call } = &frame
                    && self.ended_before(&server, reason, call.as_deref())
                {
                    self.forget_voice();
                    self.end_call().await;
                    if let Some((text, failed)) = closed_words(reason) {
                        self.voice_error(text, failed);
                    }
                    self.voice_status();
                    return;
                }
                if of_a_call
                    && self.call.is_none()
                    && self.conns.get(&server).is_some_and(|c| c.joining)
                    // (A refusal without a name is of whatever was asked last.)
                    && !matches!(&frame, Frame::Error { call: None, .. })
                {
                    if self.early.len() < EARLY {
                        self.early.push((server, frame));
                    }
                    return;
                }
                if let Some(call) = &self.call
                    && call.server == server
                    && call.call.signal(&frame)
                {
                    return;
                }
                match &frame {
                    Frame::Ready(ready) => {
                        if let Some(conn) = self.conns.get_mut(&server) {
                            conn.limits = ready.server.limits;
                            conn.file_key = ready.file_key.clone();
                            conn.features = ready.server.features.clone();
                            conn.has_avatar = ready.me.avatar.is_some();
                            conn.bot = ready.me.bot;
                            let guest = ready.server.is_guest(ready.me.role);
                            let was_guest = std::mem::replace(&mut conn.guest, guest);
                            // Someone who was a guest brings their pictures
                            // along once they are taken.
                            if was_guest && !guest {
                                let held = (conn.has_avatar, ready.me.card.clone());
                                self.bring_pictures(&server, &held);
                            }
                        }
                        if !ready.server.has("table") {
                            self.table_gone(&server, &games_off());
                        }
                    }
                    Frame::Server { server: info } => {
                        if let Some(conn) = self.conns.get_mut(&server)
                            && conn.pin.as_deref() == Some(info.id.as_str())
                        {
                            conn.limits = info.limits;
                            conn.features = info.features.clone();
                            if !info.has("table") {
                                self.table_gone(&server, &games_off());
                            }
                        }
                    }
                    // What arrives at the table goes to the game, not
                    // through the window.
                    Frame::TableData {
                        id, from, bytes, ..
                    } => {
                        if let Some(table) = &self.table
                            && table.server == server
                            && table.id == *id
                            && let Some(inlet) = &table.inlet
                        {
                            inlet.deliver(from, bytes.clone());
                        }
                        return;
                    }
                    Frame::Table { id, users, .. } => {
                        if self
                            .table
                            .as_ref()
                            .is_some_and(|t| t.server == server && t.id == *id)
                        {
                            if users.is_empty() {
                                self.table_gone(&server, &crate::ui::i18n::t("games.ended.closed"));
                            } else {
                                if let Some(table) = &mut self.table {
                                    table.users.clone_from(users);
                                }
                                self.start_game();
                                self.tell_waiting();
                            }
                        }
                    }
                    Frame::Error {
                        reference: Some(reference),
                        message,
                        ..
                    } if self
                        .table
                        .as_ref()
                        .is_some_and(|t| t.server == server && t.id == *reference) =>
                    {
                        let why = message.clone();
                        self.table_gone(&server, &why);
                    }
                    // A join the server refuses is said like this, not
                    // with `voice_closed`: nothing is coming, and asking
                    // again would be refused again.
                    // (One that is named and comes before the join's task
                    // has handed the call over was kept for it above. One
                    // without a name ends what is wanted, and the call is
                    // left when it comes.)
                    Frame::Error {
                        reference,
                        message,
                        code,
                        call,
                    } if reference.as_deref() == Some("voice_join")
                        && match &self.call {
                            Some(c) => c.call.mark().means(&frame),
                            // One that is named is of a join that is left
                            // by now.
                            None => call.is_none(),
                        }
                        && (self.call.as_ref().is_some_and(|c| c.server == server)
                            || self.conns.get(&server).is_some_and(|c| c.joining)
                                && self.want_voice.as_ref().is_some_and(|(s, _)| *s == server)) =>
                    {
                        self.join_refused(code, message).await;
                    }
                    // Only the server the call is on refuses its screen: what
                    // another one says of a call it has no part in is not
                    // an answer to anything asked of it.
                    Frame::Error { reference, .. }
                        if reference.as_deref() == Some("screen_start")
                            && self.call.as_ref().is_some_and(|c| c.server == server) =>
                    {
                        self.want_share = false;
                        self.share_waits = None;
                        self.parked = None;
                        self.voice_status();
                    }
                    // Another size of what is watched: not now. Whether it
                    // was that, or the watching, the window tells apart.
                    Frame::Error {
                        code,
                        reference: Some(user),
                        ..
                    } if code == "rate_limited"
                        && self.call.as_ref().is_some_and(|c| c.server == server) =>
                    {
                        self.sizes.refused(user, Instant::now());
                    }
                    Frame::Error {
                        reference, message, ..
                    } if reference.as_deref() == Some("camera_start")
                        && self.call.as_ref().is_some_and(|c| c.server == server) =>
                    {
                        self.camera_refused(message);
                        return;
                    }
                    // A still that came too soon is followed by the next:
                    // nothing to tell anybody.
                    Frame::Error { reference, .. }
                        if reference.as_deref() == Some("camera_snap") =>
                    {
                        return;
                    }
                    Frame::CameraSnap { user, data } => {
                        self.still_came(&server, user, data);
                        return;
                    }
                    Frame::CameraCodecs { accepts }
                        if self.call.as_ref().is_some_and(|c| c.server == server) =>
                    {
                        self.camera_codecs(accepts);
                        return;
                    }
                    Frame::LayersWanted { kind, layers } => {
                        if self.call.as_ref().is_some_and(|c| c.server == server) {
                            self.layers_wanted(*kind, layers);
                        }
                        return;
                    }
                    Frame::LayerShown {
                        user,
                        kind,
                        layer,
                        layers,
                    } => {
                        if self.call.as_ref().is_some_and(|c| c.server == server) {
                            self.layer_shown(*kind, user, *layer, layers);
                        }
                        return;
                    }
                    Frame::VoiceState { state } => self.still_gone(&server, state),
                    Frame::FileTicket { id, url } => {
                        self.ticket(&server, id, Ok(url.clone()));
                        return;
                    }
                    Frame::Eph { e } => {
                        // A list of files nobody can read is no message.
                        let Some(files) = ephemeral::files(e.meta.as_deref()) else {
                            return;
                        };
                        self.eph_arrived(&server, e, &files);
                    }
                    Frame::EphPiece { id, file, at, data } => {
                        self.eph_piece(&server, id, *file, *at, data);
                        return;
                    }
                    Frame::EphSent { id, relay, .. } => {
                        if *relay {
                            self.eph_next(&server, id);
                        } else {
                            self.eph_out.remove(&(server.clone(), id.clone()));
                        }
                    }
                    Frame::EphAck { id } => {
                        self.eph_next(&server, id);
                        return;
                    }
                    // A viewer's connection cannot show what this share is
                    // sent in: it goes on in what every such viewer can.
                    Frame::ScreenCodecs { accepts }
                        if self
                            .call
                            .as_ref()
                            .is_some_and(|c| c.server == server && c.share.is_some()) =>
                    {
                        self.screen_codecs(accepts);
                    }
                    Frame::EphEnd { id, .. } => {
                        let k = (server.clone(), id.clone());
                        self.eph_out.remove(&k);
                        if let Some((_, total, _)) = self.eph_in.remove(&k) {
                            self.eph_held = self.eph_held.saturating_sub(total);
                        }
                    }
                    Frame::Error {
                        reference: Some(id),
                        ..
                    } if self.eph_out.contains_key(&(server.clone(), id.clone())) => {
                        self.eph_out.remove(&(server.clone(), id.clone()));
                    }
                    // Removed by a moderator: the connection is ended next
                    // by the server, and not made again by itself.
                    Frame::Error { code, message, .. } if code == "kicked" || code == "banned" => {
                        if let Some(conn) = self.conns.get_mut(&server) {
                            conn.removed = Some(removed_why(code, message));
                        }
                    }
                    Frame::Error {
                        reference: Some(id),
                        message,
                        ..
                    } if self.awaited(&server, id).is_some() => {
                        self.ticket(&server, id, Err(message.clone()));
                    }
                    _ => {}
                }
                self.pass(server, frame).await;
            }
            Event::Forged { what, user } => {
                if self.grumble() {
                    log::warn!("the server passed on a {what} that {user} did not sign");
                }
            }
            Event::Unreadable(why) => {
                if self.grumble() {
                    log::warn!("a frame was not read: {why}");
                }
            }
            Event::Closed(why) => self.lost(server, why).await,
        }
    }

    /// A connection ended. What was running on it ends with it; the voice
    /// channel is remembered and joined again.
    async fn lost(&mut self, server: Key, why: Closed) {
        self.trace(|| format!("closed {why:?}"));
        self.eph_forget(&server);
        // A table is forgotten with the connection: messages missed while
        // away cannot be caught up yet, and the game would stop at the gap.
        self.table_gone(&server, &crate::ui::i18n::t("games.ended.lost"));
        if let Some(conn) = self.conns.get_mut(&server) {
            conn.close();
            // A server that lets one in and then closes is tried again
            // ever more slowly, as one that does not let one in is: the
            // count starts over only after a connection that lasted.
            if conn
                .up_at
                .take()
                .is_some_and(|at| at.elapsed() >= STAYED_UP)
            {
                conn.failures = 0;
            }
        }
        // Removed by a moderator: the server ended the connection next, and
        // coming back by itself would only be refused. It is said why.
        let removed = self.conns.get_mut(&server).and_then(|c| c.removed.take());
        // Also of a call that broke just before and was to be joined again.
        if self.want_voice.as_ref().is_some_and(|(s, _)| *s == server) {
            // What was asked for stays asked for: voice, and the share in it.
            self.rejoin_at = None;
            self.camera_loses_its_server();
        }
        if self.call.as_ref().is_some_and(|c| c.server == server) {
            self.end_call().await;
        }
        self.voice_status();
        if let Some(why) = removed {
            if let Some(conn) = self.conns.get_mut(&server) {
                conn.retry_at = None;
            }
            self.status(
                &server,
                ConnStatus::Failed {
                    why,
                    changed: false,
                },
            );
            self.gave_up(&server);
            return;
        }
        self.retry_later(&server);
    }

    async fn command(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Connect {
                address,
                invite,
                claim,
                who,
            } => {
                let asked = who.is_some();
                self.add(&address, invite, claim, who).await;
                if let Ok(address) = crate::store::canonical(&address)
                    && let Some(conn) = self.conns.get(&address)
                {
                    let who = (!conn.who.is_empty()).then(|| conn.who.clone());
                    let _ = self.store.add(&address);
                    if asked && let Err(e) = self.store.set_identity_for(&address, who.as_deref()) {
                        self.tell(Update::Notice(e));
                    }
                    self.tell_selves();
                }
            }
            Cmd::LookAgain => self.look_again(),
            Cmd::Retry {
                server,
                trust,
                invite,
            } => {
                if trust {
                    if let Err(e) = self.store.unpin(&server) {
                        self.tell(Update::Notice(e));
                        return;
                    }
                    if let Some(conn) = self.conns.get_mut(&server) {
                        conn.pin = None;
                    }
                }
                if let Some(conn) = self.conns.get_mut(&server) {
                    if invite.is_some() {
                        conn.invite = invite;
                    }
                    conn.failures = 0;
                    conn.removed = None;
                    conn.connecting = false;
                }
                self.connect(&server);
            }
            Cmd::Remove { server } => {
                self.table_gone(&server, &crate::ui::i18n::t("games.ended.removed"));
                if self.want_voice.as_ref().is_some_and(|(s, _)| *s == server) {
                    self.forget_voice();
                    self.end_call().await;
                    self.voice_status();
                }
                let id = self.conns.remove(&server).and_then(|c| c.pin.clone());
                if let Err(e) = self.store.remove(&server) {
                    self.tell(Update::Notice(e));
                }
                // What a browser had put away for it goes with it.
                self.store.forget_old_archive("", &server);
                // What was kept of how far it was read goes with it,
                // unless another entry of the list is the same server.
                if let Some(id) = id
                    && !self
                        .conns
                        .values()
                        .any(|c| c.pin.as_deref() == Some(id.as_str()))
                {
                    let _ = self.store.forget_read_marks(&id);
                    self.store.forget_old_archive(&id, &server);
                }
            }
            Cmd::SetName { who, name } => {
                let name = name.trim().to_owned();
                if !self.is_self(&who) {
                    return;
                }
                let own = self.own_mut(&who);
                if name.is_empty() || name == own.identity.name {
                    return;
                }
                let first = own.identity.name.trim().is_empty();
                own.identity.name = name.clone();
                let identity = own.identity.clone();
                if let Err(e) = self.store.save_identity(&identity) {
                    self.tell(Update::Notice(e));
                }
                let servers = self.servers_of(&who);
                // The servers that refused for want of a name are tried
                // again with it.
                if first {
                    let refused: Vec<Key> = servers
                        .iter()
                        .filter(|k| {
                            self.conns
                                .get(*k)
                                .is_some_and(|c| c.refused_nameless && !c.connecting)
                        })
                        .cloned()
                        .collect();
                    for server in refused {
                        self.connect(&server);
                    }
                }
                for server in &servers {
                    let name = name.clone();
                    self.send_to(server, |handle| async move {
                        let _ = handle.request(Request::SetName { name }).await;
                    });
                }
                self.tell_selves();
            }
            Cmd::SetIdentity(identity) => {
                if let Err(e) = self.store.save_identity_first(&identity) {
                    self.tell(Update::Notice(e));
                    return;
                }
                let was = self.first.identity.id().to_owned();
                // Another key is another person: the picture of the old one
                // is not put under it (the web client lets it go too).
                if identity.id() != was {
                    if let Err(e) = self.store.save_avatar(None, None) {
                        self.tell(Update::Notice(e));
                    }
                    self.first.avatar = None;
                    self.show_own(identity.id(), false, None);
                    // Nor is anything decided of the new one's card: what
                    // its servers hold stays.
                    if let Err(e) = self.store.forget_card(None) {
                        self.tell(Update::Notice(e));
                    }
                    self.first.card = None;
                    self.show_own(identity.id(), true, None);
                }
                // Kept beside the first before, it is the first now.
                self.others.retain(|o| o.identity.id() != identity.id());
                let servers = self.servers_of(&was);
                self.first.identity = identity;
                self.voice_ends_on(&servers).await;
                for server in servers {
                    self.reconnect(&server);
                }
                self.tell_selves();
            }
            Cmd::AddIdentity(identity) => {
                match self.store.add_identity(&identity) {
                    Ok(true) => {
                        let id = identity.id().to_owned();
                        self.others.push(Own::kept(&self.store, identity, false));
                        self.show_own(&id, false, None);
                        self.show_own(&id, true, None);
                        // Those it was chosen for waited for it.
                        for server in self.servers_of(&id) {
                            self.connect(&server);
                        }
                    }
                    Ok(false) => {}
                    Err(e) => self.tell(Update::Notice(e)),
                }
                self.tell_selves();
            }
            Cmd::RemoveIdentity(id) => {
                let Some(at) = self.others.iter().position(|o| o.identity.id() == id) else {
                    return;
                };
                let servers = self.servers_of(&id);
                for server in &servers {
                    if let Err(e) = self.store.set_identity_for(server, None) {
                        self.tell(Update::Notice(e));
                    }
                }
                if let Err(e) = self.store.remove_identity(&id) {
                    self.tell(Update::Notice(e));
                    return;
                }
                self.others.remove(at);
                self.voice_ends_on(&servers).await;
                for server in servers {
                    if let Some(conn) = self.conns.get_mut(&server) {
                        conn.who = String::new();
                    }
                    self.reconnect(&server);
                }
                // After its connections ended, which keep its files open.
                self.forget_devices(&id).await;
                self.tell_selves();
            }
            Cmd::UseIdentity { server, who } => {
                if !self.is_self(&who) || !self.conns.contains_key(&server) {
                    return;
                }
                let stored = (who != self.first.identity.id()).then_some(who);
                let Some(conn) = self.conns.get_mut(&server) else {
                    return;
                };
                if conn.who.as_str() == stored.as_deref().unwrap_or("") {
                    return;
                }
                conn.who = stored.clone().unwrap_or_default();
                if let Err(e) = self.store.set_identity_for(&server, stored.as_deref()) {
                    self.tell(Update::Notice(e));
                }
                self.voice_ends_on(std::slice::from_ref(&server)).await;
                self.reconnect(&server);
                self.tell_selves();
            }
            Cmd::SetAvatar { who, data } => {
                if !self.is_self(&who) {
                    return;
                }
                let kept = (who != self.first.identity.id()).then_some(who.as_str());
                if let Err(e) = self.store.save_avatar(kept, data.as_deref()) {
                    self.tell(Update::Notice(e));
                }
                let avatar = data.as_deref().map(base64);
                self.own_mut(&who).avatar = avatar.clone();
                for server in self.servers_of(&who) {
                    if self
                        .conns
                        .get(&server)
                        .is_some_and(|c| !c.bot && c.takes("avatar", avatar.is_some()))
                    {
                        let data = avatar.clone();
                        self.send_to(&server, |handle| async move {
                            let _ = handle.request(Request::SetAvatar { data }).await;
                        });
                    }
                }
                self.show_own(&who, false, data);
            }
            Cmd::MakeCard { path, limits } => {
                // A second while one is made is not started: it is a
                // person's doing, and the first is answered.
                if self.card_making.swap(true, Ordering::AcqRel) {
                    return;
                }
                let (making, updates) = (self.card_making.clone(), self.updates.clone());
                tokio::spawn(async move {
                    let made = tokio::task::spawn_blocking(move || {
                        crate::ui::card::prepare_card(&path, limits.0, limits.1, limits.2)
                    })
                    .await
                    .unwrap_or_else(|_| Err(crate::ui::i18n::t("core.picture.notPrepared")));
                    making.store(false, Ordering::Release);
                    let _ = updates.send(Update::CardMade(made)).await;
                });
            }
            Cmd::SetCard { who, data } => {
                if !self.is_self(&who) {
                    return;
                }
                let kept = (who != self.first.identity.id()).then_some(who.as_str());
                if let Err(e) = self.store.save_card(kept, data.as_deref()) {
                    self.tell(Update::Notice(e));
                }
                let card = data.as_deref().map(card_of);
                self.own_mut(&who).card = Some(card.clone());
                self.trace(|| format!("card set {}", data.is_some()));
                for server in self.servers_of(&who) {
                    if self
                        .conns
                        .get(&server)
                        .is_some_and(|c| c.takes("card", card.is_some()))
                    {
                        let data = card.clone().map(|(data, _)| data);
                        self.send_to(&server, |handle| async move {
                            let _ = handle.request(Request::SetCard { data }).await;
                        });
                    }
                }
                self.show_own(&who, true, data);
            }
            Cmd::Request { server, request } => {
                let updates = self.updates.clone();
                self.send_to(&server, |handle| async move {
                    if let Err(e) = handle.request(request).await
                        && let Some(said) = not_asked(&e)
                    {
                        let _ = updates.send(Update::Notice(said)).await;
                    }
                });
            }
            Cmd::Say {
                server,
                channel,
                id,
                text,
                meta,
            } => {
                let updates = self.updates.clone();
                let (to, said) = (server.clone(), id.clone());
                let sending = self.send_to(&to, |handle| async move {
                    if let Err(e) = handle.say_as(&id, &channel, &text, meta.as_deref()).await {
                        let why = unsent(&e);
                        let _ = updates.send(Update::NotSent { server, id, why }).await;
                    }
                });
                if !sending {
                    self.tell(Update::NotSent {
                        server: to,
                        id: said,
                        why: crate::ui::i18n::t("core.conn.notConnected"),
                    });
                }
            }
            Cmd::Edit {
                server,
                channel,
                id,
                text,
                meta,
            } => {
                let updates = self.updates.clone();
                let to = server.clone();
                let sending = self.send_to(&server, |handle| async move {
                    if let Err(e) = handle.edit(&channel, &id, &text, meta.as_deref()).await {
                        let _ = updates
                            .send(Update::EditRefused {
                                server: to,
                                channel,
                                id,
                                text,
                                why: unsent(&e),
                            })
                            .await;
                    }
                });
                if !sending {
                    self.tell(Update::Notice("Not connected.".into()));
                }
            }
            Cmd::Enc {
                server,
                ask: EncAsk::Anew,
                ..
            } => self.reconnect(&server),
            Cmd::Enc {
                server,
                ask: EncAsk::Renew,
                ..
            } => {
                let who = self.own_on(&server).identity.id().to_owned();
                let pin = self.conns.get(&server).and_then(|c| c.pin.clone());
                if let Some(pin) = pin {
                    // (That it failed shows with the connection that follows.)
                    if let Err(why) = self.devices.renew(&pin, &who).await {
                        log::warn!("the device was not renewed: {why:?}");
                    }
                    self.reconnect(&server);
                }
            }
            Cmd::Enc {
                server,
                channel,
                ask,
            } => {
                let updates = self.updates.clone();
                let to = server.clone();
                let sending = self.send_to(&to, |handle| async move {
                    let (channel, act) = enc_asked(&handle, channel, ask).await;
                    let _ = updates
                        .send(Update::EncAsked {
                            server,
                            channel,
                            act,
                        })
                        .await;
                });
                if !sending {
                    self.tell(Update::EncAsked {
                        server: to,
                        channel: String::new(),
                        act: Err(crate::ui::i18n::t("core.conn.notConnected")),
                    });
                }
            }
            Cmd::React {
                server,
                channel,
                id,
                emoji,
                on,
            } => {
                self.send_to(&server, |handle| async move {
                    let _ = handle.react(&channel, &id, &emoji, on).await;
                });
            }
            Cmd::Delete {
                server,
                channel,
                id,
            } => {
                self.send_to(&server, |handle| async move {
                    let _ = handle.delete(&channel, &id).await;
                });
            }
            Cmd::Act { server, id, action } => {
                let updates = self.updates.clone();
                // A server from before signed actions gets the older unsigned
                // frame, where it has one for this, as the web client does
                // (`act` in `server.svelte.ts`); for what it has none for,
                // nothing is sent.
                let signed = self.conns.get(&server).is_none_or(|c| c.has("act"));
                let sending = self.send_to(&server, |handle| async move {
                    let sent = if signed {
                        handle.act_as(&id, &action).await
                    } else {
                        handle.act_unsigned(&action).await
                    };
                    if let Err(e) = sent {
                        let _ = updates.send(Update::Notice(e.to_string())).await;
                    }
                });
                if !sending {
                    self.tell(Update::Notice("Not connected.".into()));
                }
            }
            Cmd::Fetch(wanted) => {
                let Some(conn) = self.conns.get(wanted.server()) else {
                    self.tell(Update::Picture {
                        wanted,
                        picture: None,
                    });
                    return;
                };
                let tx = self.picture_tx.clone();
                let started = self.fetcher.picture(
                    wanted.server().to_owned(),
                    conn.file_key.clone(),
                    wanted.clone(),
                    move |wanted, picture| {
                        let _ = tx.send((wanted, picture));
                    },
                );
                if !started {
                    self.tell(Update::PictureLater(wanted));
                }
            }
            Cmd::Decode { wanted, data } => {
                let tx = self.picture_tx.clone();
                let started = self
                    .fetcher
                    .local(wanted.clone(), data, move |wanted, picture| {
                        let _ = tx.send((wanted, picture));
                    });
                if !started {
                    self.tell(Update::PictureLater(wanted));
                }
            }
            Cmd::Ephemeral {
                server,
                channel,
                id,
                text,
                files,
                strip_location,
                ttl,
            } => {
                if let Err(why) = self
                    .ephemeral(&server, &channel, &id, &text, files, strip_location, ttl)
                    .await
                {
                    self.tell(Update::EphRefused { server, id, why });
                }
            }
            Cmd::EphCancel { server, id } => {
                if self.eph_out.remove(&(server.clone(), id.clone())).is_some() {
                    self.send_to(&server, |handle| async move {
                        let _ = handle.eph_cancel(&id).await;
                    });
                }
            }
            Cmd::SaveBytes { name, data, to } => {
                let updates = self.updates.clone();
                tokio::spawn(async move {
                    let error = tokio::task::spawn_blocking(move || std::fs::write(&to, &*data))
                        .await
                        .map_err(|e| e.to_string())
                        .and_then(|w| w.map_err(|e| e.to_string()))
                        .err();
                    let _ = updates.send(Update::Saved { name, error }).await;
                });
            }
            Cmd::Upload(upload) => self.upload(upload),
            Cmd::CancelUpload(local) => {
                if let Some(sending) = self.sending.remove(&local) {
                    sending.cancel.store(true, Ordering::Relaxed);
                    for (id, _) in [sending.thumb, sending.file].into_iter().flatten() {
                        self.send_to(&sending.upload.server, |handle| async move {
                            let _ = handle.request(Request::FileCancel { id }).await;
                        });
                    }
                }
            }
            Cmd::Download {
                server,
                hash,
                name,
                size,
                to,
            } => self.download(server, hash, name, size, to, false),
            Cmd::OpenPicture {
                server,
                hash,
                name,
                size,
            } => {
                let to = self.store.dir().join(OPENED);
                self.download(server, hash, name, size, to, true);
            }
            Cmd::JoinVoice { server, channel } => {
                self.forget_voice();
                self.end_call().await;
                self.want_voice = Some((server, channel));
                self.calls.by_hand();
                self.life = Lifeline::new(lifeline::now());
                self.join().await;
            }
            Cmd::LeaveVoice => {
                self.forget_voice();
                self.end_call().await;
                self.voice_status();
            }
            Cmd::SetMuted(muted) => {
                self.muted = muted;
                self.voice_state().await;
            }
            Cmd::SetDeafened(deafened) => {
                self.deafened = deafened;
                self.voice_state().await;
            }
            Cmd::TalkElsewhere(held) => {
                let was = self.talk_elsewhere.is_some();
                self.talk_elsewhere = held.then(Instant::now);
                if was != held {
                    self.trace(|| format!("talk elsewhere {held}"));
                    self.capture();
                }
            }
            Cmd::PushToTalk { on, held } => {
                if !on {
                    self.talk_elsewhere = None;
                }
                self.push_to_talk = on;
                self.talk_held = held;
                self.capture();
            }
            Cmd::SetGate(settings) => {
                let before = Settings::unpack(self.gate.swap(settings.pack(), Ordering::Relaxed));
                if before != settings {
                    self.trace(|| format!("gate {settings:?}"));
                    if let Err(e) = self.store.save_gate(settings) {
                        self.tell(Update::Notice(e));
                    }
                }
            }
            Cmd::Share(on) => {
                self.want_share = on && self.want_voice.is_some();
                let runs = self.call.as_ref().is_some_and(|c| c.share.is_some());
                self.share_waits =
                    (self.want_share && !runs).then(|| tokio::time::Instant::now() + PARK_FOR);
                if !on {
                    self.parked = None;
                }
                // Before the call is up there is nothing to ask of it yet;
                // it is asked when it is (see `Connected`).
                let server = self.call.as_ref().map(|c| c.server.clone());
                let ask_screen = self.ask_screen(&server.unwrap_or_default());
                if let Some(call) = &mut self.call
                    && call.connected
                {
                    let ask = if on {
                        ask_screen
                    } else {
                        // Asked for here, so the end that follows is not
                        // the server's doing. (Share pressed again before
                        // it comes is still wanted after it.)
                        self.share_stopping = true;
                        call.share = None;
                        Request::ScreenStop
                    };
                    let server = call.server.clone();
                    let updates = self.updates.clone();
                    let gone = || Update::Notice("The connection is gone.".into());
                    let asked = self.send_to(&server, |handle| async move {
                        if let Err(e) = handle.request(ask).await {
                            let _ = updates.send(Update::Notice(unsent(&e))).await;
                        }
                    });
                    if !asked {
                        self.tell(gone());
                    }
                    self.want_room();
                    self.voice_status();
                }
            }
            Cmd::ShareOptions(options) => self.share_with(options),
            Cmd::Camera(cmd) => self.camera_command(cmd),
            Cmd::Size { key, choice } => self.size_chosen(&key, choice),
            Cmd::AskScreen => {
                #[cfg(target_os = "linux")]
                if let Err(why) = self.store.set_portal_token(None) {
                    self.tell(Update::Notice(why));
                }
                // One that waits for a call looks at what was chosen before.
                self.parked = None;
                if let Some(call) = &mut self.call
                    && call.share.take().is_some()
                {
                    self.begin_share();
                    self.trace(|| "share asks again".into());
                }
            }
            Cmd::SetScreenVolume { user, volume } => {
                let volume = if volume.is_finite() {
                    volume.clamp(0.0, 2.0)
                } else {
                    1.0
                };
                self.trace(|| format!("screen-volume {} {volume:.1}", crate::ui::cut_id(&user)));
                if self.screen_volumes.len() < 512 || self.screen_volumes.contains_key(&user) {
                    self.screen_volumes.insert(user.clone(), volume);
                }
                if let Some(call) = &self.call {
                    for (id, track) in &call.tracks {
                        if track.kind == TrackKind::Audio
                            && track.source == Source::Screen(user.clone())
                        {
                            self.mixer.set_gain(track_key(*id), volume);
                        }
                    }
                }
            }
            Cmd::SetVolume { user, volume } => {
                let volume = if volume.is_finite() {
                    volume.clamp(0.0, 2.0)
                } else {
                    1.0
                };
                if self.volumes.len() < 512 || self.volumes.contains_key(&user) {
                    self.volumes.insert(user.clone(), volume);
                }
                if let Some(call) = &self.call {
                    for (id, track) in &call.tracks {
                        if track.source == Source::Voice(user.clone()) {
                            self.mixer.set_gain(track_key(*id), volume);
                        }
                    }
                }
            }
            Cmd::Devices { input, output } => {
                schatter_audio::choose(&input, &output);
                // A call takes them in place and goes on: its sound card
                // is opened again on the card's own thread, and nothing
                // here waits for it.
                self.trace(|| "devices chosen".into());
                self.tend();
            }
            Cmd::Poke { server, to, text } => {
                let updates = self.updates.clone();
                let key = server.clone();
                let sending = self.send_to(&server, |handle| async move {
                    let told = match handle.poke(&to, &text).await {
                        Ok(id) => Update::Poking {
                            server: key,
                            id,
                            to,
                        },
                        Err(e) => Update::Notice(e.to_string()),
                    };
                    let _ = updates.send(told).await;
                });
                if !sending {
                    self.tell(Update::Notice("Not connected.".into()));
                }
            }
            Cmd::Cue { tone, volume } => {
                let samples: Arc<[f32]> = tone.samples(volume).into();
                self.mixer.play_cue(samples);
                self.open_playback().await;
            }
            Cmd::Unbox(Some(sound)) => {
                self.mixer.play_local(&sound);
                self.open_playback().await;
            }
            Cmd::Unbox(None) => self.mixer.stop_local(),
            Cmd::Tap(sound) => {
                self.mixer.play_cue(sound.into());
                self.open_playback().await;
            }
            Cmd::PlayFile(Some(file)) => self.play_file(file),
            Cmd::PlayFile(None) => self.stop_files(),
            Cmd::StopFile(id) => self.stop_file(&id),
            Cmd::PlayHeld { id, film, data } => self.play_held(id, film, data),
            Cmd::PlaySound { sound, volume } => self.play_sound(sound, volume),
            Cmd::SoundVolume(volume) => self.sound_volume(volume),
            Cmd::Silenced(silenced) => {
                if self.silenced != silenced {
                    self.silenced = silenced;
                    if silenced {
                        self.stop_sound();
                    }
                    self.capture();
                }
            }
            Cmd::Invite {
                server,
                channel,
                game,
                seats,
            } => self.invite(server, channel, game, seats).await,
            Cmd::JoinTable {
                server,
                table,
                channel,
                game,
                seats,
            } => {
                let Some(game) = crate::play::game(game) else {
                    return;
                };
                self.leave_table().await;
                // What the core would refuse, refused here: past this, a
                // join fails only with its connection, and the table with
                // it (see `lost`).
                if !schatter_proto::valid_id(&table) {
                    self.tell(Update::Notice(crate::ui::i18n::t("native.game.notATable")));
                    return;
                }
                let updates = self.updates.clone();
                let (id, at) = (table.clone(), channel);
                let sending = self.send_to(&server, |handle| async move {
                    if let Err(e) = handle.table_join(&id, &at).await {
                        let _ = updates.send(Update::Notice(table_refusal(&e))).await;
                    }
                });
                if !sending {
                    self.tell(Update::Notice(crate::ui::i18n::t("core.conn.notConnected")));
                    return;
                }
                self.trace(|| format!("table join {table}"));
                self.table = Some(AtTable {
                    server,
                    id: table,
                    game,
                    seats: game.seats(seats) as usize,
                    users: Vec::new(),
                    inlet: None,
                });
                self.tell_waiting();
            }
            Cmd::LeaveTable => self.leave_table().await,
            Cmd::GameSound(sound) => {
                let n = self.game_sounds.wrapping_add(1);
                self.game_sounds = n;
                let clip = self.bank.get_or_insert_with(Bank::new).clip(sound.kind, n);
                // Heard deafened too, as the web client's game sounds are.
                self.mixer.play_deafened_too(clip, sound.gain());
                self.open_playback().await;
            }
            Cmd::MicTest(on) => {
                if !on {
                    self.end_test();
                } else if self.test.is_none() && self.call.is_none() {
                    self.start_test().await;
                }
            }
            Cmd::EchoCancellation(on) => {
                self.echo = on;
                self.trace(|| format!("echo-cancellation {on}"));
                let devices = self
                    .call
                    .as_ref()
                    .and_then(|c| c.devices.as_ref())
                    .or(self.test.as_ref());
                if let Some(devices) = devices {
                    devices.set_echo_cancellation(on, &self.mixer);
                }
            }
            Cmd::Monitor(on) => {
                self.monitor.store(on, Ordering::Relaxed);
                if !on {
                    self.mixer.stop_local();
                }
            }
            Cmd::Watch { user, on } => {
                let watch = self.ask_watch(Video::Screen, &user, on);
                if let Some(call) = &self.call {
                    self.send_to(&call.server, |handle| async move {
                        let _ = handle.request(watch).await;
                    });
                    if !on {
                        // Frames still on their way must not put the
                        // picture back.
                        for track in call.tracks.values() {
                            if track.source == Source::Screen(user.clone()) {
                                track.live.store(false, Ordering::Relaxed);
                            }
                        }
                    }
                }
                if !on {
                    self.stage.remove(&user);
                }
            }
        }
    }

    /// Outside a call, opens the sound card for playback (no microphone)
    /// for a tone or a game's sound, if it is not open.
    async fn open_playback(&mut self) {
        let in_call = self.call.as_ref().is_some_and(|c| c.devices.is_some());
        if !in_call && self.playback.is_none() {
            let mixer = self.mixer.clone();
            let opened = tokio::task::spawn_blocking(move || {
                Devices::open_playback(mixer, Backend::from_env())
            })
            .await;
            if let Ok(devices) = opened {
                self.playback = Some((devices, None));
            }
        }
    }

    // ----------------------------------------------------------- tables

    /// Makes a table in `channel` of `server`, sits down and invites the
    /// channel.
    async fn invite(&mut self, server: Key, channel: String, game: &str, seats: u32) {
        let Some(game) = crate::play::game(game) else {
            return;
        };
        self.leave_table().await;
        let Some(id) = crate::play::new_table_id() else {
            self.tell(Update::Notice("This system has no random numbers.".into()));
            return;
        };
        let invitation = crate::play::Invitation::to(game, seats, &id, &channel);
        // Seated before the invitation goes out: the one who invites has
        // the first seat. Both on one task, in this order; past the id
        // made here, they fail only with the connection, and the table
        // with it (see `lost`).
        let name = self.own_on(&server).identity.name.clone();
        let (text, meta) = (invitation.text(&name), invitation.meta());
        let (table, updates) = (id.clone(), self.updates.clone());
        let sending = self.send_to(&server, |handle| async move {
            let said = match handle.table_join(&table, &channel).await {
                Ok(()) => handle.say(&channel, &text, Some(&meta)).await.map(|_| ()),
                Err(e) => Err(e),
            };
            if let Err(e) = said {
                let _ = updates.send(Update::Notice(table_refusal(&e))).await;
            }
        });
        if !sending {
            self.tell(Update::Notice(crate::ui::i18n::t("core.conn.notConnected")));
            return;
        }
        self.trace(|| format!("table invite {id}"));
        self.table = Some(AtTable {
            server,
            id,
            game,
            seats: invitation.seats as usize,
            users: Vec::new(),
            inlet: None,
        });
        self.tell_waiting();
    }

    async fn leave_table(&mut self) {
        if let Some(table) = self.table.take() {
            let id = table.id.clone();
            self.send_to(&table.server, |handle| async move {
                let _ = handle.table_leave(&id).await;
            });
            self.trace(|| format!("table left {}", table.id));
            self.tell(Update::Waiting(None));
        }
    }

    /// Tells the window whom the table waits for, or that it waits for
    /// no one.
    fn tell_waiting(&self) {
        let waiting = self
            .table
            .as_ref()
            .filter(|t| t.inlet.is_none())
            .map(|t| Waiting {
                server: t.server.clone(),
                table: t.id.clone(),
                game: t.game.id,
                here: t.users.len(),
                seats: t.seats,
            });
        self.tell(Update::Waiting(waiting));
    }

    /// The table on `server` is over for this client, from outside.
    fn table_gone(&mut self, server: &str, why: &str) {
        if self.table.as_ref().is_some_and(|t| t.server == server)
            && let Some(table) = self.table.take()
        {
            self.trace(|| format!("table gone {}", table.id));
            self.tell(Update::Waiting(None));
            self.tell(Update::GameOver {
                server: table.server,
                table: table.id,
                why: why.to_owned(),
            });
        }
    }

    /// Starts the game once as many sit at the table as its invitation
    /// said play: the first the server named, in the order they sat down,
    /// are the seats; anyone after them watches.
    fn start_game(&mut self) {
        let Some(table) = &self.table else { return };
        let Some(handle) = self.handle(&table.server) else {
            return;
        };
        let seats = table.seats;
        if table.inlet.is_some() || table.users.len() < seats {
            return;
        }
        let identity = self.own_on(&table.server).identity.clone();
        let players: Vec<String> = table.users.iter().take(seats).cloned().collect();
        let seat = players
            .iter()
            .position(|p| p == identity.id())
            .map(|s| s as u32);
        let setup = Setup {
            wasm: Arc::from(table.game.wasm),
            server: handle.server_id().to_owned(),
            table: table.id.clone(),
            seats: players.clone(),
            locals: seat
                .map(|s| vec![(s, identity.clone())])
                .unwrap_or_default(),
        };
        let link = TableLink {
            table: table.id.clone(),
            out: self.sealed_tx.clone(),
        };
        let game = GameHandle::spawn(setup, move |_| Box::new(link));
        let inlet = game.inlet();
        let started = Started {
            game: table.game.id,
            server: table.server.clone(),
            handle: game,
            table: table.id.clone(),
            seat,
            seats: players,
        };
        if let Some(table) = &mut self.table {
            table.inlet = Some(inlet);
        }
        self.trace(|| format!("table game {} seat={seat:?}", started.table));
        self.tell(Update::Game(Box::new(started)));
    }

    /// What the game sent, to the table it was sent at, if this client
    /// still sits there.
    async fn sealed(&mut self, table: String, sealed: Vec<u8>) {
        let Some(at) = &self.table else { return };
        if at.id != table {
            return;
        }
        // In turn with the moves before it (see `send_to`). With as many
        // sends waiting as there may be, the server reads nothing: the
        // move is lost, as one is when the game's own queue is full (see
        // `TableLink`), and the person is told.
        let updates = self.updates.clone();
        let gone = || Update::Notice("The connection is gone.".into());
        let sending = self.send_to(&at.server, |handle| async move {
            if handle.table_send(&table, &sealed).await.is_err() {
                let _ = updates.send(gone()).await;
            }
        });
        if !sending && self.handle(&at.server).is_some() {
            self.tell(Update::Notice("The server is not taking anything.".into()));
        }
    }

    /// Closes the playback opened for a tone once it has been quiet a
    /// while.
    fn playback_due(&mut self) {
        let Some((_, quiet)) = &mut self.playback else {
            return;
        };
        if self.mixer.local_left() || self.players.busy() {
            *quiet = None;
            return;
        }
        let since = *quiet.get_or_insert_with(Instant::now);
        if since.elapsed() > Duration::from_secs(2)
            && let Some((devices, _)) = self.playback.take()
        {
            tokio::task::spawn_blocking(move || drop(devices));
        }
    }

    /// Which sound plays, and the window told when that changes.
    fn set_playing(&mut self, key: Option<String>) {
        if self.playing != key {
            self.playing = key.clone();
            self.tell(Update::SoundPlaying(key));
        }
    }

    /// Ends the sound of the soundboard that plays, or is being loaded.
    fn stop_sound(&mut self) {
        self.board.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.mixer.stop_local();
        self.set_playing(None);
        self.capture();
    }

    /// A sound of the soundboard: decoded once, then played from there.
    fn play_sound(&mut self, sound: SoundFrom, volume: f32) {
        if self.call.as_ref().is_none_or(|c| !c.connected) {
            self.tell(Update::Notice(crate::ui::i18n::t("people.sound.join")));
            return;
        }
        // Nobody would hear it.
        if self.silenced {
            self.tell(Update::Notice(crate::ui::i18n::t("people.sound.silenced")));
            return;
        }
        let key = sound.key();
        // The same pad again stops it.
        if self.board_playing() && self.playing.as_deref() == Some(key.as_str()) {
            self.stop_sound();
            return;
        }
        self.set_playing(Some(key.clone()));
        if let Some((_, samples)) = self.decoded.iter().find(|(k, _)| *k == key) {
            let samples = samples.clone();
            self.play(samples, volume);
            return;
        }
        let side = self.side_tx.clone();
        tokio::spawn(async move {
            let data = match &sound {
                SoundFrom::Server { server, file } => {
                    let ok = file.len() == 64 && file.bytes().all(|b| b.is_ascii_hexdigit());
                    let limits = schatter_core::http::Limits::new(
                        crate::sounds::MAX_BYTES,
                        Duration::from_secs(30),
                    );
                    if ok {
                        schatter_core::http::get(server, &format!("/api/file/{file}"), &limits)
                            .await
                            .ok()
                            .filter(|r| r.ok())
                            .map(|r| r.body)
                    } else {
                        None
                    }
                }
                SoundFrom::Own(path) => {
                    let path = path.clone();
                    tokio::task::spawn_blocking(move || {
                        std::fs::metadata(&path)
                            .ok()
                            .filter(|m| m.len() <= crate::sounds::MAX_BYTES as u64)
                            .and_then(|_| std::fs::read(&path).ok())
                    })
                    .await
                    .ok()
                    .flatten()
                }
            };
            let decoded = match data {
                Some(data) => tokio::task::spawn_blocking(move || crate::sounds::decode(&data))
                    .await
                    .unwrap_or_else(|_| Err("not a sound".into())),
                None => Err("not there".into()),
            };
            let _ = side
                .send(Side::Sound(key, decoded.map(Arc::new), volume))
                .await;
        });
    }

    // ---------------------------------------------------------- files

    /// What plays of the file of the chat `id`, or is on its way, ends,
    /// and is said to.
    fn stop_file(&mut self, id: &str) {
        if let Some(at) = self.files_asked.iter().position(|(_, a)| a == id) {
            let (_, id) = self.files_asked.remove(at);
            self.tell(Update::FilePlay {
                id,
                how: Playing::Done,
            });
        }
        // The window hears of it from the player.
        if let Some(p) = self.players.of(id) {
            p.stop();
        }
    }

    /// Every file of the chat that plays, or is on its way, ends.
    fn stop_files(&mut self) {
        for (_, id) in std::mem::take(&mut self.files_asked) {
            self.tell(Update::FilePlay {
                id,
                how: Playing::Done,
            });
        }
        for p in self.players.iter() {
            p.stop();
        }
    }

    /// Before the file `id` is asked for: it starts over, and the one asked
    /// for longest ago makes way where as many as play are on their way.
    fn make_way(&mut self, id: &str) {
        self.stop_file(id);
        if self.files_asked.len() >= schatter_audio::FILES {
            let (_, oldest) = self.files_asked[0].clone();
            self.stop_file(&oldest);
        }
    }

    /// The file `id` is on its way to a player, under the number returned.
    fn file_asked(&mut self, id: &str) -> u64 {
        self.file_gen = self.file_gen.wrapping_add(1);
        self.files_asked.push((self.file_gen, id.to_owned()));
        self.tell(Update::FilePlay {
            id: id.to_owned(),
            how: Playing::Checking,
        });
        self.file_gen
    }

    /// Plays a file of an ephemeral message, whose bytes are in memory and
    /// go nowhere else: 8 MB at most, and as many at once as any
    /// ([`Self::play_file`]).
    fn play_held(&mut self, id: String, film: bool, data: Arc<Vec<u8>>) {
        self.make_way(&id);
        let gen_ = self.file_asked(&id);
        let side = self.side_tx.clone();
        tokio::spawn(async move {
            // A copy: the player takes a file's bytes apart in place.
            let bytes = Arc::unwrap_or_clone(data);
            let media = if film {
                crate::film::Media::Film(bytes)
            } else {
                crate::film::Media::Sound(bytes)
            };
            let _ = side.send(Side::FileDecoded(gen_, id, Ok(media))).await;
        });
    }

    /// Plays a sound or a film of a message: fetched whole, up to
    /// [`film::SOUND_BYTES`] (a film [`film::FILM_BYTES`]), held to the
    /// hash its author signed, then read and decoded on a player's
    /// thread as it plays. Up to [`schatter_audio::FILES`] play at once,
    /// and are on their way: past them, the one asked for longest ago
    /// makes way, and once there, the one that started longest ago
    /// ([`crate::film::Players::pick`]). The same file asked again starts
    /// over. Never the server's word for what it is: what its sender said
    /// (`film`) chooses the decoder, and the bytes have to be that.
    fn play_file(&mut self, file: PlayFile) {
        self.make_way(&file.id);
        let failed = |this: &mut Self, why: &str| {
            this.tell(Update::FilePlay {
                id: file.id.clone(),
                how: Playing::Failed(why.into()),
            });
        };
        let Some(conn) = self.conns.get(&file.server) else {
            return failed(self, "not connected");
        };
        let ok_hash = file.hash.len() == 64 && file.hash.bytes().all(|b| b.is_ascii_hexdigit());
        if !ok_hash || conn.file_key.is_empty() {
            return failed(self, "not connected");
        }
        let most = if file.film {
            crate::film::FILM_BYTES
        } else {
            crate::film::SOUND_BYTES
        };
        if file.size > most as u64 {
            return failed(self, "too large");
        }
        if self.file_tasks.load(Ordering::Relaxed) >= FILES_UNDER_WAY {
            return failed(self, "not now");
        }
        let path = format!(
            "/f/{}/{}?k={}",
            file.hash,
            schatter_core::http::encode(&fetch::safe_name(&file.name)),
            schatter_core::http::encode(&conn.file_key)
        );
        let gen_ = self.file_asked(&file.id);
        let (side, tasks) = (self.side_tx.clone(), self.file_tasks.clone());
        tasks.fetch_add(1, Ordering::Relaxed);
        tokio::spawn(async move {
            let limits = schatter_core::http::Limits::new(most, Duration::from_secs(60));
            let got = schatter_core::http::get(&file.server, &path, &limits).await;
            let result = match got {
                Ok(r) if r.ok() && fetch::sha256_hex(&r.body) == file.hash.to_ascii_lowercase() => {
                    if file.film {
                        Ok(crate::film::Media::Film(r.body))
                    } else {
                        Ok(crate::film::Media::Sound(r.body))
                    }
                }
                Ok(r) if r.ok() => Err("the file is not the one that was sent".to_string()),
                Ok(r) => Err(format!("the server answered {}", r.status)),
                Err(e) => Err(e.to_string()),
            };
            tasks.fetch_sub(1, Ordering::Relaxed);
            let _ = side.send(Side::FileDecoded(gen_, file.id, result)).await;
        });
    }

    fn upload(&mut self, upload: Upload) {
        let local = upload.local;
        let Some(conn) = self.conns.get(&upload.server) else {
            self.tell(Update::Upload {
                local,
                progress: Progress::Failed(crate::ui::i18n::t("core.conn.notConnected")),
            });
            return;
        };
        if self.sending.len() >= MAX_UPLOADS || conn.limits.upload == 0 {
            self.tell(Update::Upload {
                local,
                progress: Progress::Failed("not now".into()),
            });
            return;
        }
        // None is taken there yet, and the core sends no such request: nobody
        // would answer.
        if schatter_proto::is_enc_channel(&upload.channel) {
            self.tell(Update::Upload {
                local,
                progress: Progress::Failed(crate::ui::i18n::t("encrypted.noFiles")),
            });
            return;
        }
        let max = conn.limits.upload;
        let (path, strip) = (upload.path.clone(), upload.strip_location);
        let side = self.side_tx.clone();
        self.sending.insert(
            local,
            Sending {
                upload,
                prepared: None,
                thumb: None,
                file: None,
                part: 0,
                cancel: Arc::new(AtomicBool::new(false)),
                asked_at: None,
            },
        );
        // Reading, hashing and making a thumbnail take their time; not on
        // this thread.
        tokio::task::spawn_blocking(move || {
            let prepared = fetch::prepare(&path, max, strip);
            let _ = side.blocking_send(Side::Prepared(local, Box::new(prepared)));
        });
    }

    /// The upload that waits for the ticket of the transfer `id` from
    /// `server`. A ticket is asked for once for each part, of the server
    /// the upload goes to; one that comes again, or after the part went
    /// up, or from another server, answers nothing and is no upload's.
    fn awaited(&self, server: &Key, id: &str) -> Option<u64> {
        self.sending
            .iter()
            .find(|(_, s)| s.awaits(server, id))
            .map(|(local, _)| *local)
    }

    /// Begins the next part of every upload whose turn it is, and gives up
    /// on tickets that do not come.
    fn uploads_due(&mut self) {
        let running = self.sending.values().filter(|s| s.part > 0).count();
        let mut free = UPLOADS_AT_ONCE.saturating_sub(running);
        let mut late = Vec::new();
        let mut begin = Vec::new();
        for (local, s) in &mut self.sending {
            if s.asked_at.is_some_and(|at| at.elapsed() > TICKET_WITHIN) {
                late.push(*local);
            } else if s.part == 0 && s.prepared.is_some() && free > 0 {
                free -= 1;
                begin.push(*local);
            }
        }
        for local in late {
            self.upload_failed(local, "the server did not answer".into());
        }
        for local in begin {
            self.begin_part(local);
        }
    }

    /// Asks the server for a ticket for the next part of an upload.
    fn begin_part(&mut self, local: u64) {
        let Some(s) = self.sending.get_mut(&local) else {
            return;
        };
        let Some(prepared) = &s.prepared else { return };
        let part = if s.part == 0 && prepared.thumb.is_some() {
            1
        } else {
            2
        };
        let data = match part {
            1 => prepared.thumb.as_ref().map_or(&[][..], |t| &t[..]),
            _ => &prepared.data[..],
        };
        let Ok(id) = schatter_core::new_id() else {
            return self.upload_failed(local, "no random numbers".into());
        };
        let request = Request::FileBegin {
            id: id.clone(),
            channel: s.upload.channel.clone(),
            size: data.len() as u64,
            sha256: fetch::sha256_hex(data),
        };
        let hash = fetch::sha256_hex(data);
        let server = s.upload.server.clone();
        s.part = part;
        s.asked_at = Some(Instant::now());
        if part == 1 {
            s.thumb = Some((id, hash));
        } else {
            s.file = Some((id, hash));
        }
        let Some(handle) = self.handle(&server) else {
            return self.upload_failed(local, crate::ui::i18n::t("core.conn.notConnected"));
        };
        tokio::spawn(async move {
            let _ = handle.request(request).await;
        });
    }

    /// The server's answer to `file_begin`: where the part goes, or why
    /// not. Each one starts a task that sends the part, so only the one
    /// that was asked for is taken (see [`Worker::awaited`]): a server
    /// that says it a thousand times gets the part once.
    fn ticket(&mut self, server: &Key, id: &str, url: Result<String, String>) {
        let Some(local) = self.awaited(server, id) else {
            return;
        };
        let Some(s) = self.sending.get_mut(&local) else {
            return;
        };
        if url.is_ok() && s.asked_at.take().is_none() {
            return;
        }
        let path = match url.map(|u| fetch::ticket_path(&u)) {
            Ok(Some(path)) => path,
            Ok(None) => return self.upload_failed(local, "the server's ticket is not one".into()),
            Err(why) => return self.upload_failed(local, why),
        };
        let Some(prepared) = &s.prepared else { return };
        // The same bytes, not a copy of them: a file can be 2 GB.
        let data: Arc<Vec<u8>> = if s.part == 1 {
            prepared.thumb.clone().unwrap_or_default()
        } else {
            prepared.data.clone()
        };
        let total = prepared.data.len() as u64;
        let thumb_part = s.part == 1;
        let address = s.upload.server.clone();
        let chunk = self
            .conns
            .get(&address)
            .map_or(512 * 1024, |c| c.limits.upload_chunk);
        let cancel = s.cancel.clone();
        let side = self.side_tx.clone();
        let updates = self.updates.clone();
        tokio::spawn(async move {
            let mut last = Instant::now();
            let done = fetch::send_pieces(&address, &path, &data, chunk, &cancel, |sent| {
                if !thumb_part && last.elapsed() > Duration::from_millis(250) {
                    last = Instant::now();
                    let _ = updates.try_send(Update::Upload {
                        local,
                        progress: Progress::Sending { sent, total },
                    });
                }
            })
            .await;
            let _ = side.send(Side::PartDone(local, done)).await;
        });
    }

    fn part_done(&mut self, local: u64, done: Result<(), String>) {
        if let Err(why) = done {
            return self.upload_failed(local, why);
        }
        let Some(s) = self.sending.get_mut(&local) else {
            return;
        };
        if s.part == 1 {
            // The thumbnail is there; now the file.
            s.part = 0;
            if let Some(p) = &mut s.prepared {
                p.thumb = None;
            }
            self.begin_part(local);
            return;
        }
        let Some(s) = self.sending.remove(&local) else {
            return;
        };
        let (Some(p), Some((_, hash))) = (s.prepared, s.file) else {
            return;
        };
        let meta = MetaFile {
            h: hash,
            n: p.name,
            s: p.data.len() as u64,
            m: p.mime.chars().take(100).collect(),
            w: p.size.0,
            ht: p.size.1,
            t: s.thumb.map(|(_, hash)| hash),
            sp: false,
        };
        self.tell(Update::Upload {
            local,
            progress: Progress::Done(meta),
        });
        self.uploads_due();
    }

    fn upload_failed(&mut self, local: u64, why: String) {
        if let Some(s) = self.sending.remove(&local) {
            s.cancel.store(true, Ordering::Relaxed);
            if let Some(handle) = self.handle(&s.upload.server) {
                for (id, _) in [s.thumb, s.file].into_iter().flatten() {
                    let handle = handle.clone();
                    tokio::spawn(async move {
                        let _ = handle.request(Request::FileCancel { id }).await;
                    });
                }
            }
        }
        self.tell(Update::Upload {
            local,
            progress: Progress::Failed(why),
        });
        self.uploads_due();
    }

    // -------------------------------------------------------- ephemeral

    /// Reads the files, sends the message, and keeps the files to go out
    /// once the server says it passed the message on. With `strip`, photos
    /// go without where they were taken, as uploads do: what is measured,
    /// signed, sent and shown here is what is left of them.
    #[allow(clippy::too_many_arguments)]
    async fn ephemeral(
        &mut self,
        server: &Key,
        channel: &str,
        id: &str,
        text: &str,
        picks: Vec<EphPick>,
        strip: bool,
        ttl: u32,
    ) -> Result<(), String> {
        let (Some(handle), Some(conn)) = (self.handle(server), self.conns.get(server)) else {
            return Err("Not connected.".into());
        };
        let most = conn.limits.eph_files.min(ephemeral::MAX_BYTES);
        let piece = conn.limits.eph_piece.clamp(1024, ephemeral::MAX_PIECE);
        let too_large = || {
            crate::ui::i18n::tp(
                "chat.eph.tooLarge",
                &[("size", &crate::ui::chat::size(most))],
            )
        };
        let mut files: Vec<ephemeral::File> = Vec::with_capacity(picks.len());
        let mut datas = Vec::with_capacity(picks.len());
        let mut total: u64 = 0;
        for pick in picks.into_iter().take(ephemeral::MAX_FILES) {
            // Its size before its bytes: what is too large by itself is
            // not read.
            let path = pick.path.clone();
            let size =
                tokio::task::spawn_blocking(move || std::fs::metadata(&path).map(|m| m.len()))
                    .await
                    .map_err(|e| e.to_string())?
                    .map_err(|e| format!("{}: {e}", cut_name(&pick.name)))?;
            if size > most {
                return Err(too_large());
            }
            let (path, name) = (pick.path.clone(), pick.name.clone());
            let (read, data, mime) = tokio::task::spawn_blocking(move || {
                std::fs::read(&path).map(|data| {
                    let (read, mime) = (data.len() as u64, fetch::mime_of(&data, &name));
                    let data = if strip {
                        crate::strip::stripped_bytes(&data).unwrap_or(data)
                    } else {
                        data
                    };
                    (read, data, mime)
                })
            })
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| format!("{}: {e}", cut_name(&pick.name)))?;
            if data.is_empty() || read != size {
                return Err(format!(
                    "{}: {}",
                    cut_name(&pick.name),
                    crate::ui::i18n::t("core.file.empty")
                ));
            }
            total = total.saturating_add(data.len() as u64);
            if total > most {
                return Err(too_large());
            }
            let hash = ephemeral::hash(&data);
            if files.iter().any(|f| f.hash == hash) {
                return Err(crate::ui::i18n::t("chat.file.duplicate"));
            }
            files.push(ephemeral::File {
                name: ephemeral::file_name(&pick.name),
                size: data.len() as u64,
                hash,
                mime,
                spoiler: pick.spoiler,
            });
            datas.push(Arc::new(data));
        }
        // Sealed where the conversation is, and then a little larger. Not
        // on this thread: it is what encrypting 8 MB takes.
        let packed = {
            let (channel, id) = (channel.to_owned(), id.to_owned());
            let (files, datas) = (files.clone(), datas.clone());
            tokio::task::spawn_blocking(move || handle.pack(&channel, &id, &files, datas))
                .await
                .map_err(|e| e.to_string())?
                .map_err(|e| unsent(&e))?
        };
        if packed.len() > most && !packed.is_empty() {
            return Err(crate::ui::i18n::tp(
                "chat.eph.tooLarge",
                &[("size", &crate::ui::chat::size(most))],
            ));
        }
        let going = packed.data().to_vec();
        // On a task of its own (see `send_to`); its files are kept from
        // now on, for the server cannot say it passed the message on
        // before it has it. Should sending fail, they are let go of in
        // `side`.
        let side = self.side_tx.clone();
        let (key, eph_id) = (server.clone(), id.to_owned());
        let (channel, text) = (channel.to_owned(), text.to_owned());
        let sending = self.send_to(server, |handle| async move {
            if let Err(e) = handle
                .ephemeral_as(&eph_id, &channel, &text, &packed, ttl)
                .await
            {
                let _ = side.send(Side::EphFailed(key, eph_id, unsent(&e))).await;
            }
        });
        if !sending {
            return Err("The server is not taking anything.".into());
        }
        if !datas.is_empty() {
            self.tell(Update::EphOwn {
                server: server.clone(),
                id: id.to_owned(),
                files: datas,
            });
            self.eph_out.insert(
                (server.clone(), id.to_owned()),
                EphOut {
                    sizes: files.iter().map(|f| f.size).collect(),
                    files: going,
                    file: 0,
                    at: 0,
                    last: None,
                    piece,
                },
            );
        }
        Ok(())
    }

    /// The last piece of ours went through (or the message did): the next.
    fn eph_next(&mut self, server: &Key, id: &str) {
        let k = (server.clone(), id.to_owned());
        let Some(out) = self.eph_out.get_mut(&k) else {
            return;
        };
        if let Some((file, got)) = out.last.take() {
            self.tell(Update::EphGot {
                server: server.clone(),
                id: id.to_owned(),
                author: self.own_on(server).identity.id().to_owned(),
                file,
                got,
            });
        }
        let Some(out) = self.eph_out.get_mut(&k) else {
            return;
        };
        while out.file < out.files.len() && out.at >= out.files[out.file].len() {
            out.file += 1;
            out.at = 0;
        }
        let Some(data) = out.files.get(out.file) else {
            self.eph_out.remove(&k);
            return;
        };
        let end = (out.at + out.piece).min(data.len());
        let piece = data[out.at..end].to_vec();
        let (file, at) = (out.file, out.at);
        out.at = end;
        // Of a sealed file a little more goes out than it has.
        let size = out.sizes.get(file).copied().unwrap_or(0);
        out.last = Some((file, (end as u64).min(size)));
        // On a task of its own (see `send_to`): a server that acks
        // faster than it reads fills only its own queue, and then the
        // transfer fails. A connection that ends ends it in `lost`.
        let piece_id = id.to_owned();
        let sending = self.send_to(server, |handle| async move {
            let _ = handle
                .eph_piece(&piece_id, file as u32, at as u64, &piece)
                .await;
        });
        if !sending {
            self.eph_out.remove(&k);
            self.tell(Update::EphFailed {
                server: server.clone(),
                id: id.to_owned(),
                why: "The server is not taking anything.".into(),
            });
        }
    }

    /// Someone's ephemeral message arrived: room for its files, if there is.
    fn eph_arrived(
        &mut self,
        server: &Key,
        e: &schatter_core::wire::Ephemeral,
        files: &[ephemeral::File],
    ) {
        let (id, author) = (e.id.as_str(), e.author.as_str());
        if files.is_empty() || author == self.own_on(server).identity.id() {
            return;
        }
        let total: u64 = files.iter().map(|f| f.size).sum();
        let most = self
            .conns
            .get(server)
            .map_or(0, |c| c.limits.eph_files)
            .min(ephemeral::MAX_BYTES);
        let k = (server.clone(), id.to_owned());
        let room = total <= most
            && self.eph_held.saturating_add(total) <= EPH_HELD
            && self.eph_in.len() < EPH_TRANSFERS
            && !self.eph_in.contains_key(&k);
        if room {
            self.eph_in
                .insert(k, (Incoming::of(e, files), total, author.to_owned()));
            self.eph_held += total;
            return;
        }
        for file in 0..files.len() {
            self.tell(Update::EphBroken {
                server: server.clone(),
                id: id.to_owned(),
                author: author.to_owned(),
                file,
                why: EphWhy::TooMuch,
            });
        }
    }

    fn eph_piece(&mut self, server: &Key, id: &str, file: u32, at: u64, data: &str) {
        let k = (server.clone(), id.to_owned());
        let Some((incoming, total, author)) = self.eph_in.get_mut(&k) else {
            return;
        };
        let update = match incoming.take(file, at, data) {
            Ok(Piece::More) => {
                let file = file as usize;
                Update::EphGot {
                    server: server.clone(),
                    id: id.to_owned(),
                    author: author.clone(),
                    file,
                    got: incoming.got(file),
                }
            }
            Ok(Piece::Whole { file, data }) => Update::EphFile {
                server: server.clone(),
                id: id.to_owned(),
                author: author.clone(),
                file,
                data: Arc::new(data),
            },
            Err((file, broken)) => Update::EphBroken {
                server: server.clone(),
                id: id.to_owned(),
                author: author.clone(),
                file,
                why: match broken {
                    Broken::OutOfOrder => EphWhy::Damaged,
                    Broken::NotSigned => EphWhy::NotSigned,
                },
            },
        };
        if incoming.over() {
            let total = *total;
            self.eph_in.remove(&k);
            self.eph_held = self.eph_held.saturating_sub(total);
        }
        self.tell(update);
    }

    /// What was on its way to or from `server` is not coming.
    fn eph_forget(&mut self, server: &Key) {
        let mut freed = 0u64;
        self.eph_in.retain(|(s, _), (_, total, _)| {
            let keep = s != server;
            if !keep {
                freed += *total;
            }
            keep
        });
        self.eph_held = self.eph_held.saturating_sub(freed);
        self.eph_out.retain(|(s, _), _| s != server);
        self.tell(Update::EphLost {
            server: server.clone(),
        });
    }

    /// Saves a file of a message: no more than the size its message names
    /// is read, two at a time, and it is written beside its place and
    /// renamed into it once its hash is the one signed.
    fn download(
        &mut self,
        server: Key,
        hash: String,
        name: String,
        size: u64,
        to: std::path::PathBuf,
        open: bool,
    ) {
        let Some(conn) = self.conns.get(&server) else {
            return;
        };
        let ok_hash = hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit());
        if !ok_hash || conn.file_key.is_empty() {
            return;
        }
        if self.downloads.waiting.load(Ordering::Relaxed) >= DOWNLOADS_QUEUED {
            let error = "too many downloads at once".to_owned();
            self.tell(if open {
                Update::Opened {
                    name,
                    got: Err(error),
                }
            } else {
                Update::Saved {
                    name,
                    error: Some(error),
                }
            });
            return;
        }
        let path = format!(
            "/f/{hash}/{}?k={}",
            schatter_core::http::encode(&fetch::safe_name(&name)),
            schatter_core::http::encode(&conn.file_key)
        );
        let max = download_cap(size);
        let updates = self.updates.clone();
        let downloads = self.downloads.clone();
        downloads.waiting.fetch_add(1, Ordering::Relaxed);
        tokio::spawn(async move {
            let turn = downloads.gate.clone().acquire_owned().await;
            let limits = schatter_core::http::Limits::new(max, Duration::from_secs(600));
            let got = match turn {
                Ok(_) => schatter_core::http::get(&server, &path, &limits).await,
                Err(_) => Err(Error::Closed),
            };
            let body = match got {
                Ok(r) if r.ok() && fetch::sha256_hex(&r.body) == hash.to_ascii_lowercase() => {
                    Ok(r.body)
                }
                Ok(r) if r.ok() => Err("the file is not the one that was sent".to_owned()),
                Ok(r) => Err(format!("the server answered {}", r.status)),
                Err(e) => Err(e.to_string()),
            };
            let kept = match body {
                Ok(body) => {
                    let name = name.clone();
                    tokio::task::spawn_blocking(move || {
                        if open {
                            keep_to_open(&to, &name, &body)
                        } else {
                            save_beside(&to, &body)
                                .map(|()| to)
                                .map_err(|e| e.to_string())
                        }
                    })
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|w| w)
                }
                Err(e) => Err(e),
            };
            downloads.waiting.fetch_sub(1, Ordering::Relaxed);
            let update = if open {
                Update::Opened { name, got: kept }
            } else {
                Update::Saved {
                    name,
                    error: kept.err(),
                }
            };
            let _ = updates.send(update).await;
        });
    }

    // ------------------------------------------------------------ voice

    async fn join(&mut self) {
        let Some((server, channel)) = self.want_voice.clone() else {
            return;
        };
        // A call takes the microphone from a test.
        self.end_test();
        let Some(conn) = self.conns.get(&server).filter(|c| c.handle.is_some()) else {
            // Not connected yet: joined when it is.
            self.voice_status();
            return;
        };
        // One join on a server at a time: what is wanted now is joined
        // once the one under way is answered (see `joined`), after its
        // call was left, if it is not the one wanted.
        if conn.joining {
            return;
        }
        // On a task of its own, in turn with what else goes to the server
        // (see `send_to`): its call is handed back to `joined`.
        let generation = conn.generation;
        let (tx, key, at) = (self.joined_tx.clone(), server.clone(), channel.clone());
        let sending = self.send_to(&server, |handle| async move {
            // What this client can show, H.264 and VP8: the server tells
            // whoever shares in another codec to send one of these, and
            // says to this client's share what each viewer can show.
            let joined =
                Call::join_with_video(&handle, &at, &[VideoCodec::H264, VideoCodec::Vp8]).await;
            let _ = tx.send((key, generation, at, joined)).await;
        });
        if sending {
            if let Some(conn) = self.conns.get_mut(&server) {
                conn.joining = true;
            }
        } else {
            self.forget_voice();
            self.voice_error(crate::ui::i18n::t("voice.err.notConnected"), true);
        }
        self.voice_status();
    }

    /// A join's task ended. Its call is taken if it is still the one
    /// wanted, on the connection that is up, and no other was taken
    /// meanwhile; otherwise it is left, and what is wanted now joined.
    async fn joined(&mut self, (server, generation, channel, joined): Joined) {
        let current = match self.conns.get_mut(&server) {
            Some(conn) => {
                conn.joining = false;
                conn.generation == generation
            }
            None => false,
        };
        let early = std::mem::take(&mut self.early);
        let early = early.into_iter().filter(|(s, _)| *s == server);
        let early: Vec<Frame> = early.map(|(_, frame)| frame).collect();
        let wanted = current
            && self.call.is_none()
            && self.want_voice.as_ref() == Some(&(server.clone(), channel.clone()));
        if wanted && let Ok(call) = &joined {
            self.calls.sent(call.mark().id(), &channel);
        }
        let call = match joined {
            Ok(call) if wanted => call,
            Err(e) if wanted => {
                self.forget_voice();
                self.voice_error(join_notice(&e), true);
                self.voice_status();
                return;
            }
            outdated => {
                if let Ok(call) = outdated {
                    self.leave(&server, call);
                }
                if self.call.is_none() {
                    self.join().await;
                }
                return;
            }
        };
        // Refused already.
        for frame in &early {
            if let Frame::Error { code, message, .. } = frame
                && call.mark().means(frame)
            {
                self.leave(&server, call);
                self.join_refused(code, message).await;
                return;
            }
        }
        // The microphone: through the voice gate and encoded where it is
        // captured, handed over here. What the gate does not let through
        // is not sent at all: the others hear silence, and the server
        // forwards nothing.
        let side = self.side_tx.clone();
        let mut encoder = VoiceEncoder::new();
        let settings = self.gate.clone();
        let speaking = self.speaking.clone();
        let mic_on = self.mic_on.clone();
        let board_queue = self.board.clone();
        let board_volume = self.board_volume.clone();
        let mut gate = Gate::new(Settings::unpack(settings.load(Ordering::Relaxed)));
        let (mic_db, mic_open, monitor, monitor_mixer) = (
            self.mic_db.clone(),
            self.mic_open.clone(),
            self.monitor.clone(),
            self.mixer.clone(),
        );
        let mut last: Option<Instant> = None;
        // Where in the microphone's time each frame lies, in samples: the
        // frames it delivered, and the time it was silent (muted, a device
        // that stalled). The other side plays a pause as a pause, however
        // long nothing was sent.
        let mut at: u64 = 0;
        let mut began: Option<Instant> = None;
        // Nothing of the microphone is taken before this side has said
        // whether it is muted.
        let armed = Arc::new(AtomicBool::new(false));
        let is_armed = armed.clone();
        // A sound system that does not answer can take seconds to say so;
        // the connection must not stand still for it.
        if let Some((devices, _)) = self.playback.take() {
            tokio::task::spawn_blocking(move || drop(devices));
        }
        let mixer = self.mixer.clone();
        let opened = tokio::task::spawn_blocking(move || {
            Devices::open(
                mixer,
                Box::new(move |pcm: &[f32]| {
                    if !is_armed.load(Ordering::Relaxed) {
                        return;
                    }
                    let now = Instant::now();
                    if last.is_some_and(|last| now.duration_since(last) > CAPTURE_GAP) {
                        gate.reset();
                        // Nothing came for a while: the clock went on.
                        // Whole frames, from when capture began, so that
                        // jitter in when frames arrive does not show.
                        let since = began.map_or(0, |b| now.duration_since(b).as_micros() as u64);
                        let frames = since / 20_000;
                        at = at.max(frames.saturating_mul(schatter_audio::FRAME as u64));
                    }
                    began.get_or_insert(now);
                    last = Some(now);
                    let this = at;
                    at = at.saturating_add(schatter_audio::FRAME as u64);
                    let wanted = Settings::unpack(settings.load(Ordering::Relaxed));
                    if wanted != gate.settings() {
                        gate.set(wanted);
                    }
                    // The microphone only while it is meant to be open: it
                    // may be taken for a sound of the soundboard alone.
                    let open = mic_on.load(Ordering::Relaxed);
                    let sent = open && gate.process(pcm).is_some();
                    speaking.store(open && gate.speaking(), Ordering::Relaxed);
                    mic_db.store(
                        if open { frame_db(pcm) } else { -100.0 }.to_bits(),
                        Ordering::Relaxed,
                    );
                    mic_open.store(sent, Ordering::Relaxed);
                    let voice = if sent { gate.sent() } else { None };
                    if let Some(voice) = voice
                        && monitor.load(Ordering::Relaxed)
                    {
                        monitor_mixer.play_local(voice);
                    }
                    // A sound of the soundboard, mixed in.
                    let mut sound = [0f32; schatter_audio::FRAME];
                    let loud = f32::from_bits(board_volume.load(Ordering::Relaxed));
                    let playing = {
                        let mut queue = board_queue.lock().unwrap_or_else(|e| e.into_inner());
                        let n = queue.len().min(schatter_audio::FRAME);
                        for (to, from) in sound.iter_mut().zip(queue.drain(..n)) {
                            *to = from * loud;
                        }
                        n > 0
                    };
                    let frame = match (voice, playing) {
                        (Some(voice), true) => {
                            for (to, v) in sound.iter_mut().zip(voice) {
                                *to = (*to + v).clamp(-1.0, 1.0);
                            }
                            Some(&sound[..])
                        }
                        (Some(voice), false) => Some(voice),
                        (None, true) => Some(&sound[..]),
                        (None, false) => None,
                    };
                    if let Some(out) = frame
                        && let Ok(encoder) = &mut encoder
                        && let Ok(frame) = encoder.encode(out)
                    {
                        // Late sound is worth nothing: full means dropped.
                        let _ = side.try_send(Side::Voice(frame, this));
                    }
                }),
                Backend::from_env(),
            )
        })
        .await;
        let Ok(devices) = opened else {
            self.forget_voice();
            self.leave(&server, call);
            self.voice_error(crate::ui::i18n::t("voice.media.other"), true);
            self.voice_status();
            return;
        };
        devices.set_echo_cancellation(self.echo, &self.mixer);
        armed.store(true, Ordering::Relaxed);
        self.mixer.set_silent(self.deafened);
        self.call = Some(InCall {
            accepts: Codecs::ALL,
            offered: None,
            server,
            call,
            channel,
            connected: false,
            connected_at: None,
            tracks: HashMap::new(),
            share: None,
            camera: false,
            camera_accepts: Codecs::ALL,
            camera_offered: None,
            screen_wanted: vec![Layer::High],
            camera_wanted: vec![Layer::High],
            estimate: None,
            devices: Some(devices),
        });
        for frame in &early {
            if let Some(call) = &self.call {
                call.call.signal(frame);
            }
        }
        self.voice_state().await;
        self.voice_status();
    }

    async fn voice_state(&mut self) {
        self.mixer.set_silent(self.deafened);
        self.capture();
        if let Some(call) = &self.call {
            let (muted, deafened) = (self.muted, self.deafened);
            self.send_to(&call.server, |handle| async move {
                let _ = handle
                    .request(Request::VoiceState { muted, deafened })
                    .await;
            });
        }
    }

    /// Leaves a call on a task of its own, in turn with what else goes to
    /// its server (see `send_to`): what is asked of the server next, a
    /// join among it, comes after the leaving and is not undone by it. Not
    /// connected, or the server takes nothing: the call is dropped, which
    /// leaves it too, only not in turn with anything.
    fn leave(&self, server: &str, call: Call) {
        self.send_to(server, |_| call.leave());
    }

    /// Looks after the sound devices of the call (see `Devices::tend`):
    /// ones chosen anew are taken, one that was lost is made up for by
    /// the system's default, and the person hears of that once. The call
    /// goes on through all of it, with the microphone's gate, encoder and
    /// clock as they are: a break in what is captured is a pause to the
    /// others like any other.
    fn tend(&mut self) {
        let Some(devices) = self.call.as_ref().and_then(|c| c.devices.as_ref()) else {
            return;
        };
        let tended = devices.tend();
        for told in &tended.told {
            self.trace(|| format!("devices {told:?}"));
            self.tell(Update::Notice(device_notice(told)));
        }
        if tended.changed {
            self.voice_status();
        }
    }

    /// A key held while another program is in front is said to be held again
    /// and again: once it no longer is, whatever became of what looks at it,
    /// it is held no more.
    fn elsewhere_due(&mut self) {
        if self
            .talk_elsewhere
            .is_some_and(|said| said.elapsed() >= crate::elsewhere::STALE)
        {
            self.talk_elsewhere = None;
            self.trace(|| "talk elsewhere stale".into());
            self.capture();
        }
    }

    /// Whether the microphone is taken: not while muted or deafened, and
    /// with push to talk only while its key is held.
    fn capture(&self) {
        let mic = !self.muted
            && !self.deafened
            && !self.silenced
            && (!self.push_to_talk || self.talk_held || self.talk_elsewhere.is_some());
        self.mic_on.store(mic, Ordering::Relaxed);
        // A sound of the soundboard keeps capture going: it is sent with
        // what is captured, and the microphone itself is left out.
        let on = mic || self.board_playing();
        if let Some(call) = &self.call
            && let Some(devices) = &call.devices
        {
            devices.set_capture(on);
        }
    }

    /// The microphone, through the gate, measured and not sent; heard
    /// here while monitored.
    async fn start_test(&mut self) {
        if let Some((devices, _)) = self.playback.take() {
            tokio::task::spawn_blocking(move || drop(devices));
        }
        let settings = self.gate.clone();
        let speaking = self.speaking.clone();
        let (mic_db, mic_open, monitor, monitor_mixer) = (
            self.mic_db.clone(),
            self.mic_open.clone(),
            self.monitor.clone(),
            self.mixer.clone(),
        );
        let mut gate = Gate::new(Settings::unpack(settings.load(Ordering::Relaxed)));
        let mixer = self.mixer.clone();
        let opened = tokio::task::spawn_blocking(move || {
            Devices::open(
                mixer,
                Box::new(move |pcm: &[f32]| {
                    let wanted = Settings::unpack(settings.load(Ordering::Relaxed));
                    if wanted != gate.settings() {
                        gate.set(wanted);
                    }
                    let open = gate.process(pcm).is_some();
                    speaking.store(gate.speaking(), Ordering::Relaxed);
                    mic_db.store(frame_db(pcm).to_bits(), Ordering::Relaxed);
                    mic_open.store(open, Ordering::Relaxed);
                    if open
                        && monitor.load(Ordering::Relaxed)
                        && let Some(voice) = gate.sent()
                    {
                        monitor_mixer.play_local(voice);
                    }
                }),
                Backend::from_env(),
            )
        })
        .await;
        match opened {
            Ok(devices) => {
                // No microphone: no test, and the words say why, as the
                // web client's does.
                if let Status::Missing(_) = devices.input() {
                    self.tell(Update::TestError(Some(crate::ui::i18n::t(
                        "voice.media.noDevice",
                    ))));
                    tokio::task::spawn_blocking(move || drop(devices));
                    return;
                }
                self.tell(Update::TestError(None));
                devices.set_echo_cancellation(self.echo, &self.mixer);
                devices.set_capture(true);
                self.test = Some(devices);
            }
            Err(_) => self.tell(Update::TestError(Some(crate::ui::i18n::t(
                "voice.media.other",
            )))),
        }
    }

    fn end_test(&mut self) {
        if let Some(devices) = self.test.take() {
            self.speaking.store(false, Ordering::Relaxed);
            self.mic_db.store((-100f32).to_bits(), Ordering::Relaxed);
            self.mic_open.store(false, Ordering::Relaxed);
            self.mixer.stop_local();
            tokio::task::spawn_blocking(move || drop(devices));
        }
    }

    /// The soundboard's volume changed: what plays goes on at the new
    /// one, what is sent from the next frame on and what is heard here
    /// from what is left of it.
    fn sound_volume(&mut self, volume: f32) {
        let volume = if volume.is_finite() {
            volume.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.board_volume.store(volume.to_bits(), Ordering::Relaxed);
        let left: Vec<f32> = self
            .board
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|s| s * volume)
            .collect();
        if !left.is_empty() {
            self.mixer.stop_local();
            self.mixer.play_local(&left);
        }
    }

    fn board_playing(&self) -> bool {
        !self
            .board
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty()
    }

    /// Plays a sound of the soundboard: into what is sent and here.
    fn play(&mut self, samples: Arc<Vec<f32>>, volume: f32) {
        let volume = if volume.is_finite() {
            volume.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let scaled: Vec<f32> = samples.iter().map(|s| s * volume).collect();
        self.board_volume.store(volume.to_bits(), Ordering::Relaxed);
        {
            let mut queue = self.board.lock().unwrap_or_else(|e| e.into_inner());
            // Another sound replaces the one playing. What waits is as
            // the sound is: the volume is taken as it is sent.
            queue.clear();
            queue.extend(samples.iter().copied());
        }
        self.mixer.stop_local();
        self.mixer.play_local(&scaled);
        self.capture();
    }

    fn voice_status(&self) {
        let status = match &self.call {
            Some(call) => {
                let missing = |status: Status| match status {
                    Status::Ok(_) => None,
                    Status::Missing(why) => Some(why),
                };
                VoiceStatus {
                    server: Some(call.server.clone()),
                    channel: Some(call.channel.clone()),
                    connected: call.connected,
                    sharing: call.share.is_some() || self.parked.is_some(),
                    camera: self.want_camera,
                    no_input: call.devices.as_ref().and_then(|d| missing(d.input())),
                    no_output: call.devices.as_ref().and_then(|d| missing(d.output())),
                }
            }
            // Not in a call but meaning to be (the connection is being
            // made again): the window shows that, and offers to leave.
            None => VoiceStatus {
                server: self.want_voice.as_ref().map(|(s, _)| s.clone()),
                channel: self.want_voice.as_ref().map(|(_, c)| c.clone()),
                // What waits for it is on, and can be turned off.
                sharing: self.parked.is_some(),
                camera: self.want_camera,
                ..Default::default()
            },
        };
        self.tell(Update::Voice(status));
    }

    /// Tells why voice is not there; it stays in the window until read.
    fn voice_error(&self, text: String, failed: bool) {
        self.tell(Update::VoiceError { text, failed });
    }

    /// The server does not let this person in, said in its words until the
    /// person puts them away, as the web client's note (`onRefused`).
    async fn join_refused(&mut self, code: &str, message: &str) {
        let words = if message.trim().is_empty() {
            code
        } else {
            message
        };
        self.forget_voice();
        self.end_call().await;
        self.voice_error(words.to_owned(), false);
        self.voice_status();
    }

    /// Whether the server says that someone ended (thrown out, joined on
    /// another device) the call that is being made anew here just now: by
    /// the name it had, or, without names, while there is no other. It is
    /// not made anew then. A call from before the person joined another is
    /// none of it.
    fn ended_before(&self, server: &str, reason: &str, call: Option<&str>) -> bool {
        if !on_purpose(reason) || self.want_voice.as_ref().is_none_or(|(s, _)| s != server) {
            return false;
        }
        match call {
            Some(name) => {
                let now = self.call.as_ref().map(|c| c.call.mark().id());
                now != Some(name) && self.calls.of_this_stay(name)
            }
            None => self.call.is_none() && self.rejoin_at.is_some(),
        }
    }

    /// The call is over although nobody ended it, and not joined again by
    /// itself: why stays in the window until it is read.
    fn stay_out(&mut self, why: &str) {
        self.forget_voice();
        self.voice_error(crate::ui::i18n::t(why), false);
        self.voice_status();
    }

    /// Looks at the clock, now and then: a call that has been away for too
    /// long is given up on (`Lifeline`).
    fn still_there(&mut self, now: u64) {
        let Some((server, _)) = &self.want_voice else {
            return;
        };
        let conn = self.conns.get(server);
        let up = conn.is_some_and(|c| c.handle.is_some())
            && self.call.as_ref().is_some_and(|c| c.connected);
        self.life.tick(now, up);
        let joining = conn.is_some_and(|c| c.joining);
        if self.call.is_none() && !joining && self.life.gone(now) {
            self.stay_out("voice.closed.away");
        }
    }

    /// Voice is no longer wanted: not now, and not again by itself. So
    /// nothing of this person is shown either.
    fn forget_voice(&mut self) {
        self.want_voice = None;
        self.want_share = false;
        self.share_waits = None;
        self.parked = None;
        self.camera_settles();
        self.rejoin_at = None;
        self.voice_tries = 0;
    }

    /// Whether to write this complaint about the server to the log: the
    /// first few, then one in a hundred. A server can make as many as it
    /// likes; the log is not the place they pile up.
    fn grumble(&mut self) -> bool {
        self.unread = self.unread.saturating_add(1);
        self.unread <= 5 || self.unread.is_multiple_of(100)
    }

    /// Ends the call, if there is one, and tells the server. What is
    /// wanted (`want_voice`) is the caller's to decide.
    /// The server says that someone watching this share cannot show what it
    /// is sent in, and lists what they can (`screen_codecs`). As the web
    /// client does it: what every such viewer so far can show is kept, and
    /// the share goes on in the best of it that this client sends. Here the
    /// share's encoder changes, from a whole picture, and nothing is asked
    /// of the server: every picture says what it is in, and its time runs
    /// on, so those who watch see no break but the new keyframe. Nothing
    /// new, nothing is done; nothing left that this client sends, that
    /// viewer cannot be helped, the others keep their picture, and the
    /// sharer is told once a share.
    fn screen_codecs(&mut self, accepts: &[String]) {
        let Some(call) = &mut self.call else { return };
        let Some(share) = &mut call.share else { return };
        let now = call.accepts.and(Codecs::named(accepts));
        if now == call.accepts {
            return;
        }
        let Some(codec) = now.best() else {
            if !self.no_codec_told {
                self.no_codec_told = true;
                self.tell(Update::Notice(crate::ui::i18n::t("native.share.noCodec")));
            }
            self.trace(|| "share codec none".into());
            return;
        };
        call.accepts = now;
        if share.encode_in(codec) {
            let vp8 = codec == VideoCodec::Vp8;
            self.trace(|| format!("share codec {}", if vp8 { "VP8" } else { "H264" }));
        }
    }

    /// Starts sending the screen into the call, whose slots for it are
    /// there: with the share kept from the call before, if it still fits
    /// what is asked, or with a new one.
    fn begin_share(&mut self) {
        self.no_codec_told = false;
        let Some(call) = &mut self.call else { return };
        let mbit = self
            .conns
            .get(&call.server)
            .map_or(1, |c| c.limits.screen_mbit.max(1));
        let options = self.share_options.clone();
        let ceiling = options.bitrate(mbit);
        let rate = Rate::new(
            Instant::now(),
            ceiling,
            options.fps,
            options.motion,
            options.sound,
            call.estimate,
        );
        let ranked = self
            .conns
            .get(&call.server)
            .is_some_and(|c| c.has("codecs"));
        let codec = share_codec(ranked, call.accepts, call.offered);
        let kept = self.parked.take();
        call.share = Some(match kept.filter(|share| share.fits(&options)) {
            Some(mut share) => {
                *share.behind.lock().unwrap_or_else(|e| e.into_inner()) = call.call.screen_behind();
                share.tune(&options, rate, ceiling);
                share.encode_in(codec);
                share.whole_picture();
                share.pause(false);
                if self.trace {
                    println!("TRACE share kept");
                }
                share
            }
            None => share_on_a_thread(
                self.side_tx.clone(),
                (rate, ceiling),
                options,
                codec,
                (self.stage.clone(), self.store.clone()),
                Arc::new(std::sync::Mutex::new(call.call.screen_behind())),
                None,
            ),
        });
        // Said before there was a share to tell it to.
        if let Some(call) = &mut self.call
            && let Some(share) = &mut call.share
        {
            share.beside(&call.screen_wanted);
        }
        // The core looks for room for all of it; until it has found some
        // the share sends what the estimate allows.
        self.want_room();
    }

    /// Takes how the screen is to be shared. A share that runs follows:
    /// its size, pictures a second, bit rate and kind at once; what it
    /// looks at and its pointer with a new look at the screen, in the
    /// slots it has; its sound by being asked of the server again; which
    /// programs' sound that is, by its links alone.
    fn share_with(&mut self, options: ShareOptions) {
        if self.share_options == options {
            return;
        }
        // The card asked for again: one that was left stays so until the
        // program starts anew, and the sharer is told again.
        self.card_left_told &= options.gpu;
        self.share_options = options.clone();
        if self.parked.as_ref().is_some_and(|s| !s.fits(&options)) {
            self.parked = None;
        }
        let Some(call) = &mut self.call else { return };
        let Some(share) = &mut call.share else { return };
        if share.options.sound != options.sound {
            // The slots are the server's: taken back and asked for again,
            // in that order. The end that comes between is this side's.
            self.share_stopping = true;
            call.share = None;
            let server = call.server.clone();
            let start = self.ask_screen(&server);
            self.want_room();
            self.send_to(&server, |handle| async move {
                if handle.request(Request::ScreenStop).await.is_ok() {
                    let _ = handle.request(start).await;
                }
            });
            self.trace(|| "share asked again".into());
        } else if !share.fits(&options) {
            call.share = None;
            self.begin_share();
            self.trace(|| "share looks elsewhere".into());
        } else if share.only_hears_otherwise(&options) {
            // Nothing of the pictures changes: their rate stays what the
            // connection has shown it can be.
            share.hear(&options);
            self.trace(|| "share hears others".into());
        } else {
            let mbit = self
                .conns
                .get(&call.server)
                .map_or(1, |c| c.limits.screen_mbit.max(1));
            let ceiling = options.bitrate(mbit);
            let rate = Rate::new(
                Instant::now(),
                ceiling,
                options.fps,
                options.motion,
                options.sound,
                call.estimate,
            );
            share.tune(&options, rate, ceiling);
            self.want_room();
            self.trace(|| "share tuned".into());
        }
    }

    /// Someone else goes to `servers` from now on: a call there is left,
    /// and one still being joined is no longer wanted, so that whoever
    /// comes does not find themselves in a voice channel unasked.
    async fn voice_ends_on(&mut self, servers: &[Key]) {
        let on = |server: &Key| servers.contains(server);
        if self.call.as_ref().is_some_and(|c| on(&c.server))
            || self.want_voice.as_ref().is_some_and(|(s, _)| on(s))
        {
            self.forget_voice();
            self.end_call().await;
            self.voice_status();
        }
    }

    async fn end_call(&mut self) {
        self.share_stopping = false;
        // A key held through the end of a call does not talk in the next.
        self.talk_elsewhere = None;
        self.capture();
        if let Some(mut call) = self.call.take() {
            for track in call.tracks.values() {
                track.live.store(false, Ordering::Relaxed);
                if let Some(key) = camera::on_stage(&track.source) {
                    self.stage.remove(&key);
                }
            }
            self.stage.drop_stills();
            self.sizes.clear();
            self.mixer.clear();
            // A sound of the soundboard stops with the call, and is not
            // heard in the next.
            self.stop_sound();
            self.speaking.store(false, Ordering::Relaxed);
            // A share still wanted waits for the call that follows.
            self.parked = None;
            if let Some(share) = call.share.take()
                && self.want_share
            {
                share.pause(true);
                self.parked = Some(share);
            }
            if self.want_share {
                self.share_waits = Some(tokio::time::Instant::now() + PARK_FOR);
            }
            // Now that no share puts it up again.
            self.stage.remove(OWN_SCREEN);
            // Closing a sound card can take its time, and a driver that
            // hangs must not hang the connection with it.
            if let Some(devices) = call.devices.take() {
                tokio::task::spawn_blocking(move || drop(devices));
            }
            self.leave(&call.server, call.call);
            self.trace(|| "voice left".into());
        }
        self.camera_stopping = None;
        self.camera_settles();
    }

    async fn voice_event(&mut self, event: Option<VoiceEvent>) {
        let Some(call) = &mut self.call else { return };
        match event {
            Some(VoiceEvent::Connected) => {
                self.calls.taken();
                call.connected = true;
                call.connected_at = Some(Instant::now());
                if self.want_share {
                    // After the join, which went before it to this server.
                    let server = call.server.clone();
                    let start = self.ask_screen(&server);
                    self.send_to(&server, |handle| async move {
                        let _ = handle.request(start).await;
                    });
                }
                if self.want_camera {
                    self.ask_camera();
                }
                self.trace(|| "voice connected".into());
                self.voice_status();
            }
            Some(VoiceEvent::Track {
                track,
                kind,
                source,
            }) => {
                let live = Arc::new(AtomicBool::new(true));
                let mut decoder = None;
                if kind == TrackKind::Video
                    && let Some(key) = camera::on_stage(&source)
                {
                    decoder = decode_on_a_thread(
                        key,
                        self.stage.clone(),
                        keyframe_asker(&self.side_tx, track),
                        live.clone(),
                        self.trace,
                        &self.decoders,
                    );
                }
                // The gain is the person's, set for every track of theirs
                // (1 when they have no volume): never one a track id kept
                // from someone before.
                if let Source::Voice(user) = &source {
                    let volume = self.volumes.get(user).copied().unwrap_or(1.0);
                    self.mixer.set_gain(track_key(track), volume);
                }
                let screen_sound = match (&source, kind) {
                    (Source::Screen(user), TrackKind::Audio) => {
                        let volume = self.screen_volumes.get(user).copied().unwrap_or(1.0);
                        self.mixer.set_gain(track_key(track), volume);
                        Some(user.clone())
                    }
                    _ => None,
                };
                call.tracks.insert(
                    track,
                    Track {
                        source,
                        kind,
                        decoder,
                        live,
                        asked_keyframe: None,
                        gap: false,
                        budget: AudioBudget::new(Instant::now()),
                    },
                );
                if let Some(user) = screen_sound {
                    self.tell(Update::ScreenSound { user, on: true });
                }
            }
            Some(VoiceEvent::TrackEnded { track }) => {
                if let Some(ended) = call.tracks.remove(&track) {
                    ended.live.store(false, Ordering::Relaxed);
                    self.mixer.remove(track_key(track));
                    if ended.kind == TrackKind::Video
                        && let Some(key) = camera::on_stage(&ended.source)
                    {
                        self.stage.remove(&key);
                    }
                    if ended.kind == TrackKind::Audio
                        && let Source::Screen(user) = &ended.source
                    {
                        self.tell(Update::ScreenSound {
                            user: user.clone(),
                            on: false,
                        });
                    }
                }
            }
            Some(VoiceEvent::Audio {
                track,
                data,
                contiguous,
                ..
            }) => {
                // Decoded here, on the thread every server shares: no
                // more than the sound's own time allows, so that a server
                // that sends faster than anyone speaks costs this thread
                // no more than one that does not.
                if let Some(t) = call.tracks.get_mut(&track)
                    && t.budget.take(Instant::now(), &data)
                {
                    self.mixer.push(track_key(track), &data, contiguous);
                }
            }
            Some(VoiceEvent::Video {
                track,
                codec,
                data,
                contiguous,
            }) => {
                // A decoder that cannot keep up loses pictures here. What
                // follows a lost picture builds on something that is not
                // there, so a whole one is asked for.
                let lost = match call.tracks.get_mut(&track) {
                    Some(Track {
                        decoder: Some(decoder),
                        gap,
                        ..
                    }) => {
                        let after_gap = *gap || !contiguous;
                        *gap = decoder.try_send((codec, data, after_gap)).is_err();
                        *gap || !contiguous
                    }
                    // A screen that found no thread free when it came: the
                    // thread of one that ended may have been at its last
                    // picture still. It is asked again with a frame, which
                    // is lost either way.
                    Some(Track {
                        decoder: decoder @ None,
                        kind: TrackKind::Video,
                        source,
                        live,
                        ..
                    }) if live.load(Ordering::Relaxed) => {
                        // (Or a camera that is watched again.)
                        *decoder = decode_on_a_thread(
                            camera::on_stage(source).unwrap_or_default(),
                            self.stage.clone(),
                            keyframe_asker(&self.side_tx, track),
                            live.clone(),
                            self.trace,
                            &self.decoders,
                        );
                        decoder.is_some()
                    }
                    _ => false,
                };
                if lost {
                    ask_keyframe(call, track);
                }
            }
            Some(VoiceEvent::ScreenReady { .. }) if !self.want_share => {
                // Slots for this screen that nobody here asked for: the
                // screen is the person's to show, not the server's to
                // take. Nothing is captured, and the server is told to
                // take the slots back.
                let server = call.server.clone();
                self.send_to(&server, |handle| async move {
                    let _ = handle.request(Request::ScreenStop).await;
                });
            }
            // The core says it once for each time the slots come; a screen
            // that is being captured is not captured a second time.
            Some(VoiceEvent::ScreenReady { .. }) if call.share.is_some() => {}
            Some(VoiceEvent::ScreenReady { first, .. }) => {
                call.offered = first;
                self.share_waits = None;
                self.begin_share();
                self.pictures_sent = 0;
                self.trace(|| "sharing on".into());
                self.voice_status();
            }
            Some(VoiceEvent::ScreenEnded) => {
                call.share = None;
                self.want_room();
                self.tell(Update::Share(None));
                self.stage.remove(OWN_SCREEN);
                if taken_away(&mut self.want_share, &mut self.share_stopping) {
                    self.tell(Update::Notice(crate::ui::i18n::t("voice.share.failed")));
                }
                self.share_waits = self
                    .want_share
                    .then(|| tokio::time::Instant::now() + PARK_FOR);
                self.trace(|| "sharing off".into());
                self.voice_status();
            }
            Some(VoiceEvent::KeyframeWanted) => {
                if let Some(share) = &call.share {
                    share.whole_picture();
                }
            }
            Some(
                event @ (VoiceEvent::CameraReady { .. }
                | VoiceEvent::CameraEnded
                | VoiceEvent::CameraKeyframeWanted),
            ) => self.camera_event(event),
            Some(VoiceEvent::SmallKeyframeWanted { video, .. }) => {
                let share = match video {
                    Video::Screen => call.share.as_ref(),
                    Video::Camera => self.camera.as_ref().map(|lens| lens.share()),
                };
                if let Some(share) = share {
                    share.whole_small_picture();
                }
            }
            Some(VoiceEvent::Estimate(bits)) => {
                self.estimated(bits);
            }
            Some(VoiceEvent::Link(link)) => {
                if self.trace {
                    println!(
                        "TRACE link estimate={} rtt={} lost_out={} lost_in={}",
                        link.estimate.unwrap_or(0),
                        link.rtt_ms.unwrap_or(0),
                        link.lost_out.unwrap_or(0),
                        link.lost_in.unwrap_or(0),
                    );
                }
                self.line_measured(&link);
            }
            Some(VoiceEvent::Closed(why)) => {
                let was_up = call.connected;
                let held = call
                    .connected_at
                    .is_some_and(|at| at.elapsed() > Duration::from_secs(30));
                self.end_call().await;
                if why == "left" {
                    self.forget_voice();
                    self.voice_status();
                    return;
                }
                self.trace(|| format!("voice closed {why}"));
                // Made again by itself only when it was a connection that
                // worked and then broke, or that the server starts over
                // now and then. Everything else is someone's decision
                // (thrown out, joined from another device, the channel
                // gone) or would only fail the same way again.
                let broke = matches!(
                    why.as_str(),
                    "renegotiate"
                        | "connection_lost"
                        | "protocol_error"
                        | "negotiation_failed"
                        | "server_error"
                ) || why.starts_with("the connection")
                    || why.starts_with("the server's");
                if held {
                    self.voice_tries = 0;
                }
                if was_up && broke && self.want_voice.is_some() && self.voice_tries < VOICE_TRIES {
                    // Not at once every time: a server that ends every
                    // call it is asked for is not asked in a loop.
                    let wait = Duration::from_millis(250) * 2u32.saturating_pow(self.voice_tries);
                    self.voice_tries += 1;
                    self.rejoin_at = Some(tokio::time::Instant::now() + wait);
                } else {
                    self.forget_voice();
                    if let Some((text, failed)) = closed_words(&why) {
                        self.voice_error(text, failed);
                    }
                }
                self.voice_status();
            }
            // It never ends without a word; whatever it was, nothing would
            // make it again.
            None => {
                self.forget_voice();
                self.end_call().await;
                self.voice_error(crate::ui::i18n::t("voice.err.ended"), true);
                self.voice_status();
            }
        }
    }

    /// No slots came for a screen that is wanted: not in this call, or no
    /// call to be back in. It is not looked at any more, and not when they
    /// come after all: that is the person's to press.
    fn share_waited(&mut self) {
        let here = self.call.as_ref().is_some_and(|c| c.connected);
        self.share_waits = None;
        self.want_share = false;
        self.parked = None;
        self.trace(|| "share let go".into());
        self.tell(Update::Notice(crate::ui::i18n::t(if here {
            "voice.share.failed"
        } else {
            "voice.share.away"
        })));
        self.voice_status();
    }

    async fn side(&mut self, side: Side) {
        match side {
            Side::Prepared(local, prepared) => {
                match *prepared {
                    Ok(prepared) => {
                        if let Some(s) = self.sending.get_mut(&local) {
                            let total = prepared.data.len() as u64;
                            s.prepared = Some(prepared);
                            self.tell(Update::Upload {
                                local,
                                progress: Progress::Sending { sent: 0, total },
                            });
                        }
                        self.uploads_due();
                    }
                    Err(why) => self.upload_failed(local, why),
                }
                return;
            }
            Side::PartDone(local, done) => return self.part_done(local, done),
            Side::Sound(key, decoded, volume) => {
                let key_of = key.clone();
                match decoded {
                    Ok(samples) => {
                        self.decoded.retain(|(k, _)| *k != key);
                        self.decoded.push((key, samples.clone()));
                        let over = self.decoded.len().saturating_sub(DECODED);
                        self.decoded.drain(..over);
                        // Another press that came while this one loaded
                        // has the say, as in the web client.
                        if self.call.is_some() && self.playing.as_deref() == Some(key_of.as_str()) {
                            self.play(samples, volume);
                        }
                    }
                    Err(_) => {
                        if self.playing.as_deref() == Some(key_of.as_str()) {
                            self.set_playing(None);
                        }
                        self.tell(Update::Notice(crate::ui::i18n::t(
                            "voice.soundboard.failed",
                        )));
                    }
                }
                return;
            }
            Side::FileDecoded(gen_, id, result) => {
                // Not one wanted any more: it was replaced or stopped.
                let Some(at) = self.files_asked.iter().position(|(g, _)| *g == gen_) else {
                    return;
                };
                self.files_asked.remove(at);
                match result {
                    Ok(media) => {
                        // It may wait a moment for the one before to end:
                        // not on this thread.
                        let (player, mixer, trace, at) = (
                            self.players.pick(&id),
                            self.mixer.clone(),
                            self.trace,
                            id.clone(),
                        );
                        let started = tokio::task::spawn_blocking(move || {
                            player.start(at, media, mixer, trace)
                        })
                        .await
                        .unwrap_or_else(|_| Err("not now".into()));
                        match started {
                            Ok(()) => {
                                self.open_playback().await;
                                self.tell(Update::FilePlay {
                                    id,
                                    how: Playing::Sounding,
                                });
                            }
                            Err(why) => self.tell(Update::FilePlay {
                                id,
                                how: Playing::Failed(why),
                            }),
                        }
                    }
                    Err(why) => self.tell(Update::FilePlay {
                        id,
                        how: Playing::Failed(why),
                    }),
                }
                return;
            }
            Side::EphFailed(server, id, why) => {
                self.eph_out.remove(&(server.clone(), id.clone()));
                self.tell(Update::EphFailed { server, id, why });
                return;
            }
            Side::Filmed(..) | Side::CameraSent(_) | Side::Still(_) => {
                return self.camera_side(side);
            }
            Side::ShareFailed(of, why) if self.is_camera(&of) => {
                return self.camera_failed(&why);
            }
            // A share that waits for a call and cannot go on: nobody is
            // shown it now, and the next call looks at the screen afresh.
            Side::ShareFailed(of, _)
                if self
                    .parked
                    .as_ref()
                    .is_some_and(|s| Arc::ptr_eq(&s.token, &of)) =>
            {
                self.parked = None;
                return;
            }
            _ => {}
        }
        let Some(call) = &mut self.call else { return };
        match side {
            Side::Voice(frame, at) => {
                call.call
                    .send_voice_at(&frame, schatter_audio::FRAME as u32, at)
            }
            Side::Picture(codec, frame) => {
                if call.share.is_some() {
                    call.call.send_screen_video(codec, &frame);
                    self.pictures_sent += 1;
                }
            }
            Side::Small(kind, codec, frame) => {
                let sent = match kind {
                    Video::Screen => call.share.is_some(),
                    Video::Camera => call.camera,
                };
                if sent {
                    call.call.send_layer(kind, Layer::Low, codec, &frame);
                }
            }
            Side::ScreenSound(frame) => {
                if call.share.is_some() {
                    call.call.send_screen_audio(&frame, 960);
                }
            }
            Side::ShareFailed(of, why) => {
                if !call
                    .share
                    .as_ref()
                    .is_some_and(|s| Arc::ptr_eq(&s.token, &of))
                {
                    return;
                }
                call.share = None;
                self.want_room();
                self.tell(Update::Share(None));
                self.stage.remove(OWN_SCREEN);
                self.want_share = false;
                // Why is for whoever looks into it, not for the person.
                self.trace(|| format!("share failed: {why}"));
                self.tell(Update::Notice(crate::ui::i18n::t("voice.share.failed")));
                self.voice_status();
            }
            Side::NeedKeyframe(track) => ask_keyframe(call, track),
            Side::ShareSent(sent) => {
                let Some(share) = &mut call.share else { return };
                // Once a second: whether it uses what it may, and a share
                // that was held may be let go.
                share.rate.sent(sent.bytes.saturating_mul(8), sent.skipped);
                // And whether its processor keeps up with it: the work on
                // the pictures there were, few on a screen that stands
                // still.
                let each = work_on_one(&sent);
                share.rate.worked(each);
                let plan = share.rate.tick(Instant::now());
                share.steer(plan);
                let short = u64::from(plan.bitrate) * 10 < u64::from(share.ceiling) * 9;
                let mut stats = share_stats(&sent, share.fps, plan, short);
                stats.small = !share.how.large;
                if self.trace {
                    let worked = u64::from(sent.pictures + sent.skipped).max(1);
                    println!(
                        "TRACE share {}x{} pictures={} skipped={} still={} kbit={} plan_kbit={} plan_fps={} held={} grab_us={} fit_us={} encode_us={} processor_short={} codec={}",
                        sent.width,
                        sent.height,
                        sent.pictures,
                        sent.skipped,
                        sent.still,
                        sent.bytes * 8 / 1000,
                        plan.bitrate / 1000,
                        plan.fps,
                        plan.held,
                        sent.grab_us / worked,
                        sent.fit_us / worked,
                        sent.encode_us / worked,
                        share.rate.processor_short(),
                        if sent.codec == Codec::Vp8 {
                            "VP8"
                        } else {
                            "H264"
                        },
                    );
                }
                // Nothing is lost by it, so it is said once, and not each
                // time the share is changed.
                let left = share.how.card
                    && !self.card_left_told
                    && schatter_video::hardware_left().is_some();
                self.tell(Update::Share(Some(stats)));
                if left {
                    self.card_left_told = true;
                    self.tell(Update::Notice(crate::ui::i18n::t("native.share.cardLeft")));
                }
            }
            Side::Prepared(..)
            | Side::PartDone(..)
            | Side::Sound(..)
            | Side::FileDecoded(..)
            | Side::Filmed(..)
            | Side::CameraSent(..)
            | Side::Still(..)
            | Side::EphFailed(..) => {}
        }
    }

    /// Who is how loud, for the window; and once a second for the trace.
    fn levels(&mut self) {
        let playing = self.board_playing();
        if self.board_was_playing && !playing {
            self.set_playing(None);
            self.capture();
        }
        self.board_was_playing = playing;
        let mic_live = self.test.is_some()
            || self
                .call
                .as_ref()
                .is_some_and(|c| c.devices.is_some() && c.connected);
        if mic_live {
            let db = f32::from_bits(self.mic_db.load(Ordering::Relaxed));
            let open = self.mic_open.load(Ordering::Relaxed);
            self.tell(Update::Mic(Some((db, open))));
            self.told_mic = true;
            if self.trace && self.test.is_some() && self.traced.elapsed() >= Duration::from_secs(1)
            {
                self.traced = Instant::now();
                println!("TRACE mic {db:.0} open={open}");
            }
        } else if self.told_mic {
            self.told_mic = false;
            self.tell(Update::Mic(None));
        }
        let Some(call) = &self.call else { return };
        let mut levels: Vec<(String, f32)> = call
            .tracks
            .iter()
            .filter_map(|(id, track)| match &track.source {
                Source::Voice(user) => Some((user.clone(), self.mixer.level(track_key(*id)))),
                Source::Screen(_) | Source::Camera(_) => None,
            })
            .collect();
        // This person: whether the gate hears them, as the others would
        // if it is open.
        let speaking = self.speaking.load(Ordering::Relaxed)
            && !self.muted
            && !self.deafened
            && call.connected;
        if speaking != self.told_speaking {
            self.told_speaking = speaking;
            self.trace(|| format!("speaking {speaking}"));
        }
        if self.trace && self.traced.elapsed() >= Duration::from_secs(1) {
            self.traced = Instant::now();
            for (user, level) in &levels {
                println!("TRACE heard {} {level:.3}", crate::ui::cut_id(user));
            }
            if let Some(devices) = &call.devices {
                println!("TRACE playback {:.3}", devices.output_level());
            }
            if call.share.is_some() {
                println!("TRACE shared {}", self.pictures_sent);
            }
        }
        levels.push((
            self.own_on(&call.server).identity.id().to_owned(),
            if speaking { 1.0 } else { 0.0 },
        ));
        self.tell(Update::Levels(levels));
    }
}

/// What the person is told about a sound device of the call. The names
/// are the system's, cut to what a notice holds.
/// What a share is sent in, the one it is sent in by choice first: H.264
/// as every encoder here makes it (constrained baseline, packetization
/// mode 1), then VP8, for a viewer who cannot show that.
const SENDS: [VideoCodec; 2] = [VideoCodec::H264, VideoCodec::Vp8];

/// What a share starts in. Where the server ranks codecs (`codecs`), in
/// what every viewer of this call who had trouble so far can show: H.264
/// unless one of them cannot, as the web client puts its choice first in
/// the offer. Where it does not, it says nothing of a viewer who cannot
/// show the share, and the web client leaves the order to the browser,
/// which sends the first of the offer: so does this client.
fn share_codec(ranked: bool, accepts: Codecs, offered: Option<VideoCodec>) -> VideoCodec {
    if ranked {
        accepts.best().unwrap_or(VideoCodec::H264)
    } else {
        offered.unwrap_or(VideoCodec::H264)
    }
}

/// Some of [`SENDS`], one bit each, in its order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Codecs(u8);

impl Codecs {
    const ALL: Codecs = Codecs((1 << SENDS.len()) - 1);

    /// Those of [`SENDS`] a viewer's list (`screen_codecs`) names.
    fn named(accepts: &[String]) -> Codecs {
        let mut bits = 0;
        for name in accepts {
            if let Some(at) = SENDS.iter().position(|&codec| names(name, codec)) {
                bits |= 1 << at;
            }
        }
        Codecs(bits)
    }

    fn and(self, other: Codecs) -> Codecs {
        Codecs(self.0 & other.0)
    }

    /// The one a share is sent in: the first of [`SENDS`] in it.
    fn best(self) -> Option<VideoCodec> {
        SENDS
            .iter()
            .enumerate()
            .find(|(at, _)| self.0 & 1 << at != 0)
            .map(|(_, &codec)| codec)
    }
}

/// Whether `name`, as a server lists what a viewer can show (`VP8`, or
/// `H264` with its profile-level-id and packetization mode), is `codec` as
/// this client sends it. Told apart as the web client tells them apart
/// (`codecKey`): H.264 by the first four hex digits of its profile (here
/// `42e0`, constrained baseline) and the first digit of its mode (`1`); a
/// field that is missing or not a number is the web client's default
/// (`4200`, `0`).
fn names(name: &str, codec: VideoCodec) -> bool {
    let mut fields = name.split(' ');
    let kind = fields.next().unwrap_or("");
    match codec {
        VideoCodec::Vp8 => kind.eq_ignore_ascii_case("vp8"),
        VideoCodec::H264 => {
            let profile = fields
                .next()
                .and_then(|id| id.get(..4))
                .filter(|p| p.bytes().all(|b| b.is_ascii_hexdigit()))
                .unwrap_or("4200");
            let mode = fields
                .next()
                .and_then(|m| m.bytes().next())
                .filter(u8::is_ascii_digit)
                .unwrap_or(b'0');
            kind.eq_ignore_ascii_case("h264")
                && profile.eq_ignore_ascii_case("42e0")
                && mode == b'1'
        }
    }
}

/// What a call that could not be joined is told as, in the web client's
/// words: the server's own where it refused, else what went wrong.
fn join_notice(e: &Error) -> String {
    use crate::ui::i18n::t;
    match e {
        Error::Refused { message, .. } if !message.is_empty() => crate::ui::cut(message, 200),
        Error::Closed => t("voice.err.notConnected"),
        Error::Network(_) | Error::Timeout(_) => t("voice.err.connectFailed"),
        _ => t("voice.err.setup"),
    }
}

/// What is said of a request that was not made: a press on "Message" with
/// nothing after it would say nothing. What else can go wrong is the
/// connection, which says so itself.
fn not_asked(e: &Error) -> Option<String> {
    match e {
        Error::ManyTalks => Some(crate::ui::i18n::t("sidebar.dm.full")),
        // What may not go into an encrypted channel: nobody will answer it.
        Error::Unsealed => Some(unsent(e)),
        _ => None,
    }
}

/// Asks an encrypted channel for something: the id of a new one (else
/// nothing), and the id its answer will name, if one will come.
async fn enc_asked(
    handle: &Handle,
    channel: String,
    ask: EncAsk,
) -> (String, Result<Option<String>, String>) {
    let c = channel.as_str();
    let act = match ask {
        EncAsk::Create(name) => match handle.create_encrypted(&name).await {
            Ok((act, channel)) => return (channel, Ok(Some(act))),
            Err(e) => Err(e),
        },
        EncAsk::LetIn(users) => handle.let_in(c, &users).await.map(Some),
        EncAsk::TakeOut(users) => handle.take_out(c, &users).await.map(Some),
        EncAsk::Keepers(keepers) => handle.name_keepers(c, &keepers).await.map(Some),
        EncAsk::Restart(without) => handle.restart(c, &without).await.map(Some),
        EncAsk::Leave => handle.leave_channel(c).await.map(Some),
        EncAsk::Accept(shown) => handle.accept(c, &shown).await.map(Some),
        EncAsk::Forget => handle.forget_channel(c).await.map(|()| None),
        EncAsk::RemoveDevice(key) => handle.remove_device(&key).await.map(|()| None),
        EncAsk::Renew | EncAsk::Anew => Ok(None),
    };
    (String::new(), act.map_err(|e| unsent(&e)))
}

/// Why what was written did not go out, to be read beside it.
fn unsent(e: &Error) -> String {
    match e {
        Error::InDoubt => crate::ui::i18n::t("chat.sealed.doubt"),
        Error::Unsealed => crate::ui::i18n::t("encrypted.stopped"),
        Error::NoDevice => crate::ui::i18n::t("encrypted.notNow"),
        Error::Closed => crate::ui::i18n::t("core.conn.notConnected"),
        e => e.to_string(),
    }
}

/// What is said of a table that could not be joined or made, in the
/// window's language and in the web client's words: it went nowhere
/// because the connection is gone (`core.conn.notConnected`), or the
/// server refused, in its own words.
fn table_refusal(e: &schatter_core::Error) -> String {
    match e {
        schatter_core::Error::Refused { message, .. } => message.clone(),
        _ => crate::ui::i18n::t("core.conn.notConnected"),
    }
}

fn device_notice(told: &Told) -> String {
    use crate::ui::i18n::{t, tp};
    let short = |name: &str| crate::ui::cut(name, 60);
    match told {
        Told::Lost {
            input: true,
            now: Some(now),
        } => tp("native.device.micLost", &[("name", &short(now))]),
        Told::Lost {
            input: true,
            now: None,
        } => t("native.device.micLostNone"),
        Told::Lost {
            input: false,
            now: Some(now),
        } => tp("native.device.outLost", &[("name", &short(now))]),
        Told::Lost {
            input: false,
            now: None,
        } => t("native.device.outLostNone"),
        Told::NotTaken { wanted, now, .. } => tp(
            "native.device.notTaken",
            &[("wanted", &short(wanted)), ("name", &short(now))],
        ),
    }
}

/// What the end of this side's screen means for what is wanted
/// (`want_share`), given whether this side asked for the end
/// (`stopping`). Says whether the server took the screen away unasked.
///
/// The person pressed Share once. A server that takes the slots away and
/// offers them again would otherwise have the screen captured anew each
/// time (a thread, an encoder, the sound's helper, under Wayland the
/// desktop's dialog), as often as it likes. So an end nobody here asked
/// for is the end of the wish too, as when capturing fails: sharing again
/// is the person's to press.
fn taken_away(want_share: &mut bool, stopping: &mut bool) -> bool {
    if std::mem::take(stopping) {
        return false;
    }
    std::mem::take(want_share)
}

/// Asks the sender of a screen for a whole picture, once a second at
/// most: the server rations them too.
fn ask_keyframe(call: &mut InCall, track: TrackId) {
    if let Some(known) = call.tracks.get_mut(&track) {
        let due = known
            .asked_keyframe
            .is_none_or(|at| at.elapsed() > Duration::from_secs(1));
        if due {
            known.asked_keyframe = Some(Instant::now());
            call.call.request_keyframe(track);
        }
    }
}

/// How much sound of one track may be decoded: its time once and a half,
/// with half a second ahead at most. What goes beyond is dropped before it
/// is decoded.
struct AudioBudget {
    /// Milliseconds of sound that may still be decoded.
    left: f32,
    at: Instant,
}

/// Sound decoded ahead of time at most, and how much faster than its own
/// time it may come.
const AUDIO_AHEAD_MS: f32 = 500.0;
const AUDIO_PACE: f32 = 1.5;

impl AudioBudget {
    fn new(now: Instant) -> Self {
        Self {
            left: AUDIO_AHEAD_MS,
            at: now,
        }
    }

    /// Whether `packet` may be decoded now; it is counted if so.
    fn take(&mut self, now: Instant, packet: &[u8]) -> bool {
        let passed = now.saturating_duration_since(self.at).as_secs_f32() * 1000.0;
        self.at = now;
        self.left = (self.left + passed * AUDIO_PACE).min(AUDIO_AHEAD_MS);
        let length = opus_ms(packet);
        if length > self.left {
            return false;
        }
        self.left -= length;
        true
    }
}

/// How much sound an Opus packet holds, in milliseconds, from its first
/// bytes (RFC 6716, 3.1): 120 at most, and 120 for what does not say.
fn opus_ms(packet: &[u8]) -> f32 {
    let Some(&toc) = packet.first() else {
        return 120.0;
    };
    let config = toc >> 3;
    let frame = match config {
        0..=11 => [10.0, 20.0, 40.0, 60.0][usize::from(config % 4)],
        12..=15 => [10.0, 20.0][usize::from(config % 2)],
        _ => [2.5, 5.0, 10.0, 20.0][usize::from(config % 4)],
    };
    let frames = match toc & 3 {
        0 => 1.0,
        1 | 2 => 2.0,
        _ => match packet.get(1) {
            Some(count) => f32::from(count & 0x3f),
            None => return 120.0,
        },
    };
    (frame * frames).min(120.0)
}

/// How a decoder's thread says that it needs a whole picture of `track`.
/// Said too often, it is dropped: once a second is all that is asked.
fn keyframe_asker(side: &mpsc::Sender<Side>, track: TrackId) -> impl Fn() + Send + 'static {
    let side = side.clone();
    move || {
        let _ = side.try_send(Side::NeedKeyframe(track));
    }
}

/// One of the threads that decode, counted from before it starts until it
/// has ended, however it ends.
struct Decoding(Arc<AtomicUsize>);

impl Decoding {
    /// A place among the [`MAX_DECODERS`], if one is free.
    fn begin(running: &Arc<AtomicUsize>) -> Option<Self> {
        running
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                (n < MAX_DECODERS).then_some(n + 1)
            })
            .ok()
            .map(|_| Self(running.clone()))
    }
}

impl Drop for Decoding {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

/// A frame of a screen on its way to its decoder: its codec, its bytes,
/// and whether a frame before it was lost.
type Coded = (VideoCodec, Arc<[u8]>, bool);

/// A thread that turns the frames of one screen into pictures on the stage,
/// or none while [`MAX_DECODERS`] of them run. `running` counts threads,
/// not tracks: a server that ends a track and names another has not ended
/// the thread, which may be at a picture of 64 MB still, and so cannot have
/// more of them than that by naming tracks faster than they end.
fn decode_on_a_thread(
    user: String,
    stage: Stage,
    need_keyframe: impl Fn() + Send + 'static,
    live: Arc<AtomicBool>,
    trace: bool,
    running: &Arc<AtomicUsize>,
) -> Option<std::sync::mpsc::SyncSender<Coded>> {
    let counted = Decoding::begin(running)?;
    let (tx, rx) = std::sync::mpsc::sync_channel::<Coded>(8);
    std::thread::Builder::new()
        .name("decode".into())
        .spawn(move || {
            // Let go of when the thread ends, and if it never started.
            let _counted = counted;
            let Ok(mut decoder) = Decoder::new() else { return };
            // A screen a browser sends in VP8: its decoder is made with
            // its first frame. A share that changes its codec starts again
            // from a whole picture, which is asked for.
            let mut vp8: Option<schatter_video::Vp8Decoder> = None;
            let mut last = None;
            let mut shown = 0u64;
            let mut traced = Instant::now();
            // For the trace: pictures decoded, and the time decoding and
            // making them took (made_us is within decode_us).
            let (mut decoded_count, mut made_us, mut decode_us) = (0u64, 0u64, 0u64);
            // Ends when the track does: its sender is dropped, and what
            // was still on its way is not decoded.
            while let Ok((codec, frame, after_gap)) = rx.recv() {
                // The frames that were waiting when the track ended are
                // nobody's any more: none of them is decoded.
                if !live.load(Ordering::Relaxed) {
                    return;
                }
                // A frame before this one never came: VP8 cannot tell (it
                // would draw the next frames on a picture that is not
                // there), so its decoder waits for the keyframe that was
                // asked for. H.264's notices most such gaps by itself.
                if after_gap
                    && codec == VideoCodec::Vp8
                    && let Some(vp8) = &mut vp8
                {
                    vp8.lost();
                }
                if last.replace(codec).is_some_and(|was| was != codec) {
                    // What the decoder of that codec had before is no
                    // ground for what comes now.
                    match codec {
                        VideoCodec::H264 => match Decoder::new() {
                            Ok(fresh) => decoder = fresh,
                            Err(_) => return,
                        },
                        VideoCodec::Vp8 => vp8 = None,
                    }
                    need_keyframe();
                }
                // Every frame is decoded, since the next builds on it; a
                // picture is made of it only as the stage wants one. Both
                // codecs hand their picture over the same way.
                let began = Instant::now();
                let show = |yuv: schatter_video::Yuv<'_>| {
                    let size = (yuv.width, yuv.height);
                    let Some(mut wanted) = stage.wants(&user, size.0, size.1, &live) else {
                        return (size, false);
                    };
                    let began = Instant::now();
                    let made = yuv.to_rgba(wanted.width, wanted.height, &mut wanted.buffer);
                    made_us += micros(began.elapsed());
                    let put = made.is_ok_and(|made| stage.put(&user, size, made, wanted.buffer, &live));
                    (size, put)
                };
                let decoded = match codec {
                    VideoCodec::H264 => decoder.decode_with(&frame, show),
                    VideoCodec::Vp8 => vp8
                        .get_or_insert_with(schatter_video::Vp8Decoder::new)
                        .decode_with(&frame, show),
                };
                decode_us += micros(began.elapsed());
                match decoded {
                    Ok(Some(((w, h), put))) => {
                        decoded_count += 1;
                        if put {
                            shown += 1;
                        }
                        if trace && traced.elapsed() >= Duration::from_secs(1) {
                            traced = Instant::now();
                            let (r, g, b) = stage.centre(&user).unwrap_or_default();
                            let (mw, mh) = stage.made(&user).unwrap_or_default();
                            let counts = stage.counts();
                            let id = crate::ui::cut_id(&user);
                            println!(
                                "TRACE screen {id} {w}x{h} pictures={shown} centre=#{r:02x}{g:02x}{b:02x}"
                            );
                            println!(
                                "TRACE made {id} decoded={decoded_count} size={mw}x{mh} made_us={made_us} decode_us={decode_us} early={} unseen={}",
                                counts.early.load(Ordering::Relaxed),
                                counts.unseen.load(Ordering::Relaxed),
                            );
                        }
                    }
                    // Nothing to show yet: the stream was joined in the
                    // middle, or its first whole picture was lost.
                    Ok(None) if shown == 0 => need_keyframe(),
                    Ok(None) => {}
                    Err(_) => need_keyframe(),
                }
            }
        })
        .ok()?;
    Some(tx)
}

fn micros(time: Duration) -> u64 {
    u64::try_from(time.as_micros()).unwrap_or(u64::MAX)
}

/// How many shares were begun: a test counts them.
#[cfg(test)]
static SHARES: AtomicUsize = AtomicUsize::new(0);

/// Starts sharing the screen (`crates/share`), and passes on what the share
/// makes: its pictures and its sound to the call, a small picture to the
/// window, once a second what it did. A `camera` is shared the same way, and
/// its stills with it.
// `store` keeps the Wayland portal's token: only Linux has one.
#[cfg_attr(not(target_os = "linux"), allow(unused_variables))]
fn share_on_a_thread(
    side: mpsc::Sender<Side>,
    (mut rate, ceiling): (Rate, u32),
    options: ShareOptions,
    codec: VideoCodec,
    (stage, store): (Stage, Arc<Store>),
    behind: Behind,
    camera: Option<camera::LensTaker>,
) -> Share {
    #[cfg(test)]
    SHARES.fetch_add(1, Ordering::SeqCst);
    let token = Arc::new(());
    let mut how = How {
        max: options.max,
        motion: options.motion,
        card: options.gpu,
        codec: share_encodes(codec),
        ..How::default()
    };
    steer(&mut how, rate.tick(Instant::now()));
    // The sound of the screen is encoded where it is read: stereo Opus.
    let encoder = if options.sound {
        opus::Encoder::new(48_000, opus::Channels::Stereo, opus::Application::Audio).ok()
    } else {
        None
    };
    let what = schatter_share::Options {
        target: options.target.clone(),
        pointer: options.pointer,
        // Only Linux has a desktop that is asked.
        #[cfg(target_os = "linux")]
        restore: store.portal_token(),
        #[cfg(not(target_os = "linux"))]
        restore: None,
        sound: encoder.is_some(),
        programs: options.programs.clone(),
        // A camera is a mirror to its owner, before the others see it and
        // while they do.
        preview: Some(if camera.is_some() {
            (640, 640)
        } else {
            (432, 320)
        }),
        preview_every: Duration::from_millis(if camera.is_some() { 66 } else { 1000 }),
        unseen: camera.is_some(),
    };
    let sound = {
        let side = side.clone();
        let mut encoder = encoder;
        if let Some(encoder) = &mut encoder {
            let _ = encoder.set_bitrate(opus::Bitrate::Bits(128_000));
        }
        let mut out = vec![0u8; 4000];
        move |pcm: &[f32]| {
            if let Some(encoder) = &mut encoder
                && let Ok(n) = encoder.encode_float(pcm, &mut out)
            {
                let _ = side.try_send(Side::ScreenSound(out[..n].to_vec()));
            }
        }
    };
    let live = Arc::new(AtomicBool::new(true));
    let taker = ToTheCall {
        side: side.clone(),
        token: token.clone(),
        stage,
        #[cfg(target_os = "linux")]
        store,
        live: live.clone(),
        behind: behind.clone(),
        camera,
    };
    let running = schatter_share::Share::start(what, how, taker, sound)
        .inspect_err(|why| {
            let _ = side.try_send(Side::ShareFailed(token.clone(), why.clone()));
        })
        .ok();
    Share {
        running,
        token,
        rate,
        how,
        ceiling,
        fps: options.fps.clamp(1, 60),
        options,
        behind,
        small: false,
        room: true,
        live,
    }
}

/// Hands what a share makes to the thread with the calls, from the share's
/// own thread.
struct ToTheCall {
    side: mpsc::Sender<Side>,
    token: Arc<()>,
    stage: Stage,
    #[cfg(target_os = "linux")]
    store: Arc<Store>,
    live: Arc<AtomicBool>,
    behind: Behind,
    /// It is the camera, not the screen.
    camera: Option<camera::LensTaker>,
}

impl schatter_share::Taker for ToTheCall {
    fn room(&mut self) -> bool {
        let behind = self.behind.lock().unwrap_or_else(|e| e.into_inner());
        behind.load(Ordering::Relaxed) <= SHARE_WAITS
    }

    fn picture(&mut self, codec: Codec, frame: Vec<u8>, _whole: bool) {
        let codec = match codec {
            Codec::Vp8 => VideoCodec::Vp8,
            Codec::H264 => VideoCodec::H264,
        };
        // A connection that cannot take them loses pictures here, not
        // sound.
        let _ = self.side.try_send(if self.camera.is_some() {
            Side::Filmed(codec, frame)
        } else {
            Side::Picture(codec, frame)
        });
    }

    fn small_picture(&mut self, codec: Codec, frame: Vec<u8>) {
        let codec = match codec {
            Codec::Vp8 => VideoCodec::Vp8,
            Codec::H264 => VideoCodec::H264,
        };
        let kind = if self.camera.is_some() {
            Video::Camera
        } else {
            Video::Screen
        };
        let _ = self.side.try_send(Side::Small(kind, codec, frame));
    }

    fn preview(&mut self, picture: schatter_share::Picture) {
        match &self.camera {
            Some(camera) => camera.look(picture, &self.side, &self.stage, &self.live),
            None => {
                self.stage.show(OWN_SCREEN, picture, &self.live);
            }
        }
    }

    fn second(&mut self, did: Second) {
        // The window can do without one that finds no room.
        let _ = self.side.try_send(if self.camera.is_some() {
            Side::CameraSent(did)
        } else {
            Side::ShareSent(did)
        });
    }

    #[cfg(target_os = "linux")]
    fn restore(&mut self, token: Option<&str>) {
        // What the desktop gives now is kept; where it gives none, what
        // was kept is let go.
        if let Err(why) = self.store.set_portal_token(token) {
            log::info!("the screen's token is not kept: {why}");
        }
    }

    fn failed(&mut self, why: String) {
        let _ = self
            .side
            .blocking_send(Side::ShareFailed(self.token.clone(), why));
    }
}

/// How much of a file is read: what the server takes in an upload, at
/// least 64 MiB and at most [`MAX_DOWNLOAD`].
/// The most read of a download: the size its message names, and never
/// more than [`MAX_DOWNLOAD`], whatever the server takes.
fn download_cap(size: u64) -> usize {
    usize::try_from(size.min(MAX_DOWNLOAD)).unwrap_or(usize::MAX)
}

/// Writes `data` beside `to` and renames it there: a file left half
/// written is never at the place the person chose.
fn save_beside(to: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    let mut part = to.as_os_str().to_owned();
    part.push(".part");
    let part = std::path::PathBuf::from(part);
    let written = std::fs::write(&part, data).and_then(|()| std::fs::rename(&part, to));
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    written
}

/// The folder, in the program's own, where a picture to open is kept: it
/// holds the last one only.
const OPENED: &str = "opened";

/// What a picture is by its first bytes, as the extension it is opened
/// by: PNG, JPEG, GIF or WebP; none for anything else, whatever its name
/// says, so no other kind of file goes to whatever program the system
/// picks.
fn picture_kind(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if data.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("jpg")
    } else if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        Some("gif")
    } else if data.len() >= 12 && data.starts_with(b"RIFF") && &data[8..12] == b"WEBP" {
        Some("webp")
    } else {
        None
    }
}

/// Keeps picture `data` in folder `dir` to be opened, under `name` with
/// the extension its bytes say: what was kept there before goes first
/// (one that is still open elsewhere may stay), and the folder is the
/// person's alone.
fn keep_to_open(
    dir: &std::path::Path,
    name: &str,
    data: &[u8],
) -> Result<std::path::PathBuf, String> {
    let kind = picture_kind(data).ok_or_else(|| "the file is not a picture".to_owned())?;
    if let Ok(old) = std::fs::read_dir(dir) {
        for entry in old.flatten() {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| e.to_string())?;
    }
    let stem = fetch::safe_name(name);
    let stem = std::path::Path::new(&stem)
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("picture")
        .to_owned();
    let to = dir.join(format!("{stem}.{kind}"));
    save_beside(&to, data).map_err(|e| e.to_string())?;
    Ok(to)
}

/// Downloads at once: running, and asked for.
#[derive(Clone)]
struct Downloads {
    gate: Arc<tokio::sync::Semaphore>,
    waiting: Arc<std::sync::atomic::AtomicUsize>,
}

impl Default for Downloads {
    fn default() -> Self {
        Self {
            gate: Arc::new(tokio::sync::Semaphore::new(DOWNLOADS_AT_ONCE)),
            waiting: Default::default(),
        }
    }
}

/// How much of the wait before the next attempt is waited, for tests: the
/// number in `SCHATTER_RETRY_SCALE`, between a thousandth and 1; 1 where it
/// is not set or not a number. The tries and their number are the same.
fn retry_scale() -> f64 {
    static SCALE: std::sync::OnceLock<f64> = std::sync::OnceLock::new();
    *SCALE.get_or_init(|| {
        std::env::var("SCHATTER_RETRY_SCALE")
            .ok()
            .and_then(|v| v.trim().parse::<f64>().ok())
            .filter(|v| v.is_finite())
            .map_or(1.0, |v| v.clamp(0.001, 1.0))
    })
}

/// Whether a protocol fault at the login is one the web client ends on
/// (`core.conn.identityMismatch`): the server changed its id, or logged us
/// in as someone else. The other faults are a server that says nothing that
/// can be read; the web client drops those frames and tries again.
fn mismatch(e: &Error) -> bool {
    matches!(e, Error::Protocol(why)
        if why == "the server changed its id" || why == "logged in as someone else")
}

/// What a connection that cannot be made says to the person: the web
/// client's words (`core.conn.*`), or the server's own where it gave some.
fn why_failed(e: &Error) -> String {
    use crate::ui::i18n::{t, tp};
    match e {
        Error::Address(_) => t("core.conn.badAddress"),
        Error::ServerProof => t("core.conn.serverProof"),
        Error::ServerChanged { .. } => t("core.conn.identityChanged"),
        Error::Version(v) => tp(
            "core.conn.protocolVersion",
            &[
                ("server", &v.to_string()),
                ("client", &schatter_proto::PROTOCOL_VERSION.to_string()),
            ],
        ),
        Error::Protocol(_) if mismatch(e) => t("core.conn.identityMismatch"),
        Error::Refused { message, .. } if !message.trim().is_empty() => {
            crate::ui::cut(message.trim(), 300)
        }
        // What the network says is waited for, never shown; the rest is
        // not something a server did.
        _ => t("core.conn.rejectedLogin"),
    }
}

/// What a person who was kicked or banned is told: the server's words.
fn removed_why(_code: &str, message: &str) -> String {
    let message = message.trim();
    if message.is_empty() {
        crate::ui::i18n::t("core.conn.rejectedLogin")
    } else {
        crate::ui::cut(message, 300)
    }
}

/// A number in 0..1 that differs from call to call, for spreading out
/// retries; nothing depends on it being unpredictable.
fn rand_unit() -> f64 {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    f64::from(nanos % 1000) / 1000.0
}

/// A file's name in a message, short.
fn cut_name(name: &str) -> String {
    name.chars().take(80).collect()
}

#[cfg(test)]
mod tests {
    //! The thread against a real server: what the window asks for and what
    //! it is told, without a window.

    use super::*;
    use clap::Parser;
    use schatter_server::config::Config;
    use std::time::Duration;

    #[test]
    fn a_table_that_was_not_joined_is_told_in_the_windows_words() {
        use crate::ui::i18n::t;
        let gone = table_refusal(&Error::Closed);
        assert_eq!(gone, t("core.conn.notConnected"));
        assert!(!gone.starts_with("Not joined"));
        assert_eq!(
            table_refusal(&Error::Invalid("a table id")),
            t("core.conn.notConnected")
        );
        // The server's own words are its own.
        let refused = Error::Refused {
            code: "table_full".into(),
            message: "That table is full.".into(),
        };
        assert_eq!(table_refusal(&refused), "That table is full.");
    }

    /// What stands under one's own share: a page that is read is shown at
    /// the rate it is looked at, and neither it nor the few pictures of it
    /// are taken for a processor or a line that falls short.
    #[test]
    fn a_still_screen_is_shown_at_the_rate_it_is_looked_at() {
        let plan = Plan {
            bitrate: 4_000_000,
            fps: 30,
            held: false,
        };
        let still = Second {
            width: 1920,
            height: 1080,
            fps: 30,
            pictures: 1,
            still: 29,
            bytes: 1_000,
            // The one picture took 40 ms: longer than a picture has at 30.
            encode_us: 40_000,
            ..Second::default()
        };
        assert_eq!(work_on_one(&still), 40_000);
        let stats = share_stats(&still, 30, plan, false);
        assert_eq!((stats.fps, stats.limit), (30, None));
        // The same work on every picture, and half of them missed.
        let busy = Second {
            pictures: 15,
            still: 0,
            encode_us: 15 * 60_000,
            ..still
        };
        let stats = share_stats(&busy, 30, plan, false);
        assert_eq!((stats.fps, stats.limit), (15, Some(ShareLimit::Processor)));
        // Nothing encoded at all is no work, and nothing to divide by.
        assert_eq!(work_on_one(&Second::default()), 0);
        // Fewer looks than were asked for: the connection's doing.
        let fewer = Plan { fps: 10, ..plan };
        let slow = Second {
            fps: 10,
            still: 9,
            ..still
        };
        let stats = share_stats(&slow, 30, fewer, false);
        assert_eq!(stats.limit, Some(ShareLimit::Connection));
    }

    #[test]
    fn a_server_cannot_make_a_download_endless() {
        assert_eq!(download_cap(0), 0);
        assert_eq!(download_cap(100 << 20), 100 << 20);
        assert_eq!(download_cap(u64::MAX), (2usize << 30));
    }

    /// The thread's state without its thread, to hand it what a server
    /// can say, frame by frame.
    fn worker(name: &str) -> (Worker, mpsc::Receiver<Update>, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("schatter-net-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = Arc::new(Store::at(&dir).unwrap());
        let identity = store.identity("Mo").unwrap();
        let (updates_tx, updates) = mpsc::channel(UPDATES);
        let worker = Worker::new(
            identity,
            store,
            Stage::default(),
            crate::film::Players::default(),
            Settings::default(),
            false,
            updates_tx,
        );
        (worker, updates, dir)
    }

    /// The key to talk as it is heard while another program is in front
    /// opens the microphone for as long as it is said to be held, and no
    /// longer: not when nothing is said any more, not past push to talk,
    /// not into the next call.
    #[tokio::test]
    async fn a_key_held_elsewhere_is_let_go_when_it_is_no_longer_said() {
        let (mut worker, _updates, dir) = worker("elsewhere");
        let open = |w: &Worker| w.mic_on.load(Ordering::Relaxed);
        let ptt = |on| Cmd::PushToTalk { on, held: false };
        worker.command(ptt(true)).await;
        assert!(!open(&worker));
        worker.command(Cmd::TalkElsewhere(true)).await;
        assert!(open(&worker));
        // Muted, the key opens nothing.
        worker.command(Cmd::SetMuted(true)).await;
        assert!(!open(&worker));
        worker.command(Cmd::SetMuted(false)).await;
        assert!(open(&worker));
        worker.elsewhere_due();
        assert!(open(&worker), "said a moment ago");
        // What looked at the key is gone without a word.
        worker.talk_elsewhere = Instant::now().checked_sub(crate::elsewhere::STALE);
        worker.elsewhere_due();
        assert!(!open(&worker));
        worker.command(Cmd::TalkElsewhere(true)).await;
        worker.command(Cmd::TalkElsewhere(false)).await;
        assert!(!open(&worker));
        // Another way of talking, and back: the key is not held any more.
        worker.command(Cmd::TalkElsewhere(true)).await;
        worker.command(ptt(false)).await;
        assert!(open(&worker), "without push to talk it is open");
        worker.command(ptt(true)).await;
        assert!(!open(&worker));
        // The end of a call lets go as well.
        worker.command(Cmd::TalkElsewhere(true)).await;
        worker.command(Cmd::LeaveVoice).await;
        assert!(!open(&worker));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Something that takes every upload piece whole, and counts the
    /// connections that brought one.
    ///
    /// It reads the whole request before it answers. The client writes the
    /// head and the piece apart, and a socket closed with the piece unread
    /// resets the connection on Windows: the answer is lost, the client
    /// tries the piece again, and one upload is counted two or three times.
    async fn taker() -> (String, Arc<AtomicUsize>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let taken = Arc::new(AtomicUsize::new(0));
        let count = taken.clone();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                count.fetch_add(1, Ordering::Relaxed);
                tokio::spawn(async move {
                    // The whole request is read before the answer: a
                    // stream closed over bytes nobody read is reset on
                    // Windows, and the client, rightly, asks once more.
                    let mut request = Vec::new();
                    let mut buffer = [0u8; 4096];
                    loop {
                        let head = request.windows(4).position(|w| w == b"\r\n\r\n");
                        if let Some(head) = head {
                            let text = String::from_utf8_lossy(&request[..head]).to_lowercase();
                            let length = text
                                .lines()
                                .find_map(|line| line.strip_prefix("content-length:"))
                                .and_then(|n| n.trim().parse::<usize>().ok())
                                .unwrap_or(0);
                            if request.len() >= head + 4 + length {
                                break;
                            }
                        }
                        match stream.read(&mut buffer).await {
                            Ok(n) if n > 0 && request.len() < 1 << 20 => {
                                request.extend_from_slice(&buffer[..n])
                            }
                            _ => break,
                        }
                    }
                    let _ = stream
                        .write_all(
                            b"HTTP/1.1 201 Created\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
                        )
                        .await;
                });
            }
        });
        (address, taken)
    }

    fn waiting_upload(server: &str, transfer: &str) -> Sending {
        Sending {
            upload: Upload {
                local: 7,
                server: server.to_owned(),
                channel: "c".into(),
                path: "notes.txt".into(),
                strip_location: false,
            },
            prepared: Some(fetch::Prepared {
                data: Arc::new(b"what the file holds".to_vec()),
                name: "notes.txt".into(),
                mime: "text/plain".into(),
                size: (None, None),
                thumb: None,
            }),
            thumb: None,
            file: Some((transfer.to_owned(), "hash".into())),
            part: 2,
            cancel: Arc::new(AtomicBool::new(false)),
            asked_at: Some(Instant::now()),
        }
    }

    /// A server that refused a login without a name is tried again with
    /// the first name that is entered, and only that one, and only then.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_first_name_tries_again_the_servers_that_refused_without_one() {
        let (mut worker, _updates, dir) = worker("first-name");
        worker.first.identity.name = String::new();
        let nameless = "http://127.0.0.1:1".to_owned();
        let other = "http://127.0.0.1:2".to_owned();
        let changed = "http://127.0.0.1:3".to_owned();
        for address in [&nameless, &other, &changed] {
            worker
                .conns
                .insert(address.clone(), Conn::new(None, None, None));
        }
        let refusal = || Error::Refused {
            code: "bad_request".into(),
            message: "Names must be 1–48 characters.".into(),
        };
        worker.refused(nameless.clone(), refusal());
        worker.refused(
            changed.clone(),
            Error::ServerChanged {
                expected: "a".into(),
                found: "b".into(),
            },
        );
        assert!(worker.conns[&nameless].refused_nameless);
        assert!(
            !worker.conns[&changed].refused_nameless,
            "another key waits for a word"
        );
        // A server that is up, or never tried, is let be.
        assert!(!worker.conns[&other].refused_nameless);
        let who = worker.first.identity.id().to_owned();
        worker
            .command(Cmd::SetName {
                who,
                name: "Mo".into(),
            })
            .await;
        assert!(
            worker.conns[&nameless].connecting,
            "tried again with the name"
        );
        assert!(!worker.conns[&nameless].refused_nameless);
        assert!(!worker.conns[&other].connecting);
        assert!(!worker.conns[&changed].connecting);
        // A refusal after a name was entered is for another reason.
        worker.conns.get_mut(&nameless).unwrap().connecting = false;
        worker.refused(nameless.clone(), refusal());
        assert!(!worker.conns[&nameless].refused_nameless);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_ticket_said_again_or_by_another_server_sends_nothing_more() {
        let (mut worker, _updates, dir) = worker("tickets");
        let (here, taken_here) = taker().await;
        let (elsewhere, taken_elsewhere) = taker().await;
        for address in [&here, &elsewhere] {
            worker
                .conns
                .insert(address.clone(), Conn::new(None, None, None));
        }
        worker.sending.insert(7, waiting_upload(&here, "t1"));
        let ticket = |n: usize| {
            Event::Frame(Frame::FileTicket {
                id: "t1".into(),
                url: format!("/api/upload/ticket{n}"),
            })
        };
        let refusal = || {
            Event::Frame(Frame::Error {
                code: "bad_request".into(),
                message: "no".into(),
                reference: Some("t1".into()),
                call: None,
            })
        };

        // Another server knows the transfer's id (it is no secret to a
        // server that is asked second) and answers for the first: neither
        // its ticket nor its refusal is this upload's.
        worker.event(elsewhere.clone(), ticket(0)).await;
        worker.event(elsewhere.clone(), refusal()).await;
        assert!(worker.sending[&7].asked_at.is_some(), "still waiting");

        // The server it goes to says the ticket a hundred times, and then
        // takes it back.
        for n in 0..100 {
            worker.event(here.clone(), ticket(n)).await;
        }
        worker.event(here.clone(), refusal()).await;
        assert!(worker.sending.contains_key(&7), "the upload goes on");

        // The part went up once and ended once.
        let done = tokio::time::timeout(Duration::from_secs(20), worker.side_rx.recv()).await;
        assert!(matches!(done, Ok(Some(Side::PartDone(7, Ok(()))))));
        let more = tokio::time::timeout(Duration::from_millis(500), worker.side_rx.recv()).await;
        assert!(more.is_err(), "one task sent it, not a hundred");
        assert_eq!(taken_here.load(Ordering::Relaxed), 1);
        assert_eq!(taken_elsewhere.load(Ordering::Relaxed), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The core refuses it, so nobody would answer: it is said at once.
    #[tokio::test]
    async fn a_file_for_an_encrypted_channel_is_refused_at_once() {
        let (mut w, mut updates, dir) = worker("sealed-upload");
        let server = "https://a.example".to_owned();
        let mut conn = Conn::new(None, None, None);
        conn.limits.upload = 1000;
        w.conns.insert(server.clone(), conn);
        w.upload(Upload {
            local: 7,
            server,
            channel: "0123456789abcdef0123456789abcdef".into(),
            path: dir.join("a file"),
            strip_location: false,
        });
        let said = crate::ui::i18n::t("encrypted.noFiles");
        assert!(w.sending.is_empty());
        assert!(
            matches!(updates.try_recv(), Ok(Update::Upload { local: 7, progress: Progress::Failed(why) }) if why == said)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_server_the_call_is_not_on_cannot_refuse_its_screen() {
        let (mut worker, mut updates, dir) = worker("screen-start");
        worker
            .conns
            .insert("http://elsewhere".into(), Conn::new(None, None, None));
        worker.want_share = true;
        worker
            .event(
                "http://elsewhere".into(),
                Event::Frame(Frame::Error {
                    code: "forbidden".into(),
                    message: "no".into(),
                    reference: Some("screen_start".into()),
                    call: None,
                }),
            )
            .await;
        assert!(worker.want_share, "the screen is still wanted");
        // The frame itself is the window's to show, as any error is.
        assert!(matches!(updates.try_recv(), Ok(Update::Frame { .. })));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_server_that_ends_the_screen_and_offers_it_again_starts_it_once() {
        // Share is pressed once; the server takes the slots away and
        // offers them again, a hundred times.
        let (mut want, mut stopping) = (true, false);
        let mut started = 0;
        let mut told = 0;
        for _ in 0..100 {
            // `ScreenReady`: captured only while it is wanted.
            if want {
                started += 1;
            }
            // `ScreenEnded`, which nobody here asked for.
            if taken_away(&mut want, &mut stopping) {
                told += 1;
            }
        }
        assert_eq!((started, told), (1, 1));
        assert!(!want);

        // Stopped here: that end is nobody's fault, and nothing is wanted.
        let (mut want, mut stopping) = (false, true);
        assert!(!taken_away(&mut want, &mut stopping));
        assert!(!want && !stopping);

        // Share, stop and share again before the server answers any of it:
        // the end is the one asked for, and the screen is wanted after it.
        let (mut want, mut stopping) = (true, true);
        assert!(!taken_away(&mut want, &mut stopping));
        assert!(want && !stopping);
        // The next end is the server's own.
        assert!(taken_away(&mut want, &mut stopping));
    }

    #[test]
    fn screens_that_come_and_go_start_no_more_threads_than_can_be_watched() {
        let running = Arc::new(AtomicUsize::new(0));
        let stage = Stage::default();
        let begin = |n: u8, live: &Arc<AtomicBool>| {
            decode_on_a_thread(
                format!("u{n}"),
                stage.clone(),
                || {},
                live.clone(),
                false,
                &running,
            )
        };
        // What is not a picture, eight times: all a thread's queue holds,
        // in either codec, changing from frame to frame.
        let fill = |decoder: &std::sync::mpsc::SyncSender<Coded>| {
            for n in 0..8 {
                let _ = decoder.try_send(if n % 2 == 0 {
                    (
                        VideoCodec::H264,
                        Arc::from(&[0u8, 0, 0, 1, 0x65, 1, 2, 3][..]),
                        false,
                    )
                } else {
                    (
                        VideoCodec::Vp8,
                        Arc::from(&[0x10u8, 0, 0, 0x9d, 1, 0x2a, 0xff, 0x3f][..]),
                        n == 3,
                    )
                });
            }
        };

        // A server names a track, fills its queue, and names the next,
        // without ending any: a thread each for the first few, then none.
        let lives: Vec<_> = (0..100).map(|_| Arc::new(AtomicBool::new(true))).collect();
        let mut held = Vec::new();
        for (n, live) in lives.iter().enumerate() {
            let decoder = begin(n as u8, live);
            assert!(running.load(Ordering::Relaxed) <= MAX_DECODERS);
            if let Some(decoder) = decoder {
                fill(&decoder);
                held.push(decoder);
            }
        }
        assert_eq!(held.len(), MAX_DECODERS);

        // A track that ended is not decoded further: its thread leaves at
        // the next frame, whatever still waits, even with the queue held.
        for live in &lives {
            live.store(false, Ordering::Relaxed);
        }
        for decoder in &held {
            let _ = decoder.try_send((VideoCodec::H264, Arc::from(&[0u8][..]), false));
        }
        let deadline = Instant::now() + Duration::from_secs(20);
        while running.load(Ordering::Relaxed) > 0 {
            assert!(Instant::now() < deadline, "the threads never ended");
            std::thread::sleep(Duration::from_millis(5));
        }
        // And then there is room again.
        let live = Arc::new(AtomicBool::new(true));
        let again = begin(200, &live);
        assert!(again.is_some());
        drop(again);
        drop(held);
        let deadline = Instant::now() + Duration::from_secs(20);
        while running.load(Ordering::Relaxed) > 0 {
            assert!(Instant::now() < deadline, "the thread never ended");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    async fn server(dir: &std::path::Path) -> (String, Option<String>) {
        server_with(dir, &[]).await
    }

    /// One that anyone may join, beside the person who claims it.
    pub(super) async fn open_server(dir: &std::path::Path) -> (String, Option<String>) {
        server_with(dir, &["--open"]).await
    }

    async fn server_with(dir: &std::path::Path, more: &[&str]) -> (String, Option<String>) {
        let mut args = vec![
            "schatter".to_owned(),
            "--listen=127.0.0.1:0".to_owned(),
            "--voice-port=0".to_owned(),
            "--voice-ip=127.0.0.1".to_owned(),
            format!("--data-dir={}", dir.join("server").display()),
            "--guest-mode=off".to_owned(),
        ];
        args.extend(more.iter().map(|m| (*m).to_owned()));
        let server = schatter_server::Server::bind(Config::parse_from(args))
            .await
            .unwrap();
        let url = format!("http://{}", server.addr);
        let claim = server.claim_token.clone();
        tokio::spawn(async move {
            let _ = server.serve(std::future::pending::<()>()).await;
        });
        (url, claim)
    }

    async fn until<T>(
        updates: &mut mpsc::Receiver<Update>,
        what: &str,
        mut pick: impl FnMut(Update) -> Option<T>,
    ) -> T {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
        loop {
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            match tokio::time::timeout(left, updates.recv()).await {
                Ok(Some(update)) => {
                    if let Some(found) = pick(update) {
                        return found;
                    }
                }
                _ => panic!("never came: {what}"),
            }
        }
    }

    /// A PNG of 64 × 48 with a text chunk saying where it was made.
    fn photo() -> Vec<u8> {
        let mut png = Vec::new();
        image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            64,
            48,
            image::Rgba([10, 200, 30, 255]),
        ))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
        // A tEXt chunk after IHDR (8 + 25 bytes in).
        let mut chunk = Vec::new();
        let body = b"Location\0Harbour Street 1";
        chunk.extend_from_slice(&(body.len() as u32).to_be_bytes());
        chunk.extend_from_slice(b"tEXt");
        chunk.extend_from_slice(body);
        chunk.extend_from_slice(&[0, 0, 0, 0]);
        png.splice(33..33, chunk);
        png
    }

    /// The card's picture a server says we have, from the frames the
    /// thread passes on: `Some(None)` once it says there is none.
    fn own_card(update: Update, server: &str, me: &str) -> Option<Option<String>> {
        match update {
            Update::Frame { server: s, frame } if s == server => match *frame {
                Frame::Member { member } if member.id == me => Some(member.card),
                _ => None,
            },
            _ => None,
        }
    }

    /// A JPEG of `segments` before what is needed of one.
    fn jpeg(segments: &[(u8, &[u8])]) -> Vec<u8> {
        let mut out = vec![0xff, 0xd8];
        for (marker, body) in segments.iter().chain(&[(0xdb, &[9u8, 9][..])]) {
            out.extend_from_slice(&[0xff, *marker]);
            out.extend_from_slice(&(body.len() as u16 + 2).to_be_bytes());
            out.extend_from_slice(body);
        }
        out.extend_from_slice(&[0xff, 0xda, 0, 2, 1, 2, 3, 0xff, 0xd9]);
        out
    }

    /// A photo in an ephemeral message goes without where it was taken, as
    /// an upload does, unless that is switched off; and what is signed,
    /// measured, compared and shown here is what is sent.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_ephemeral_photo_goes_without_where_it_was_taken() {
        let dir = std::env::temp_dir().join(format!("schatter-net-eph-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (url, claim) = open_server(&dir.join("one")).await;
        let mut options = Options::new(&url);
        options.claim = claim;
        let pia = Identity::generate("Pia").unwrap();
        let (mut pia, _) = Session::connect(&pia, &options).await.unwrap();
        let store = Arc::new(Store::at(&dir.join("me")).unwrap());
        let identity = store.identity("Mo").unwrap();
        // SAFETY: tests of this module set it to the same value.
        unsafe { std::env::set_var("SCHATTER_AUDIO", "null") };
        let (cmds, mut updates, ends) = ends();
        start(
            identity,
            store,
            Stage::default(),
            crate::film::Players::default(),
            Settings::default(),
            false,
            ends,
        );
        cmds.send(Cmd::Connect {
            address: url,
            invite: None,
            claim: None,
            who: None,
        })
        .unwrap();
        let (server, channel, most) = until(&mut updates, "online", |u| match u {
            Update::Online { server, ready } => {
                let text = ready
                    .channels
                    .iter()
                    .find(|c| c.kind == schatter_core::wire::ChannelKind::Text);
                let most = ready.server.limits.eph_files.min(ephemeral::MAX_BYTES);
                Some((server, text.unwrap().id.clone(), most as usize))
            }
            _ => None,
        })
        .await;

        let say = |photos: &[&Vec<u8>], strip_location| {
            let id = schatter_core::new_id().unwrap();
            let files = photos.iter().enumerate().map(|(n, data)| {
                let path = dir.join(format!("{id}-{n}.jpg"));
                std::fs::write(&path, data).unwrap();
                EphPick {
                    path,
                    name: format!("{n}.jpg"),
                    spoiler: false,
                }
            });
            cmds.send(Cmd::Ephemeral {
                server: server.clone(),
                channel: channel.clone(),
                id: id.clone(),
                text: "look".into(),
                files: files.collect(),
                strip_location,
                ttl: 60,
            })
            .unwrap();
            id
        };

        let taken = jpeg(&[(0xe1, b"Exif\0\0GPS 54.32 N 10.13 E")]);
        for (strip, sent) in [(true, jpeg(&[])), (false, taken.clone())] {
            let id = say(&[&taken], strip);
            let own = until(&mut updates, "what is shown of it here", |u| match u {
                Update::EphOwn { id: i, files, .. } if i == id => Some(files),
                Update::EphRefused { why, .. } => panic!("refused: {why}"),
                _ => None,
            })
            .await;
            assert_eq!(*own[0], sent);
            let mut listed = Vec::new();
            let mut incoming = None;
            // A session passes on only what its author signed.
            let whole = loop {
                let event = tokio::time::timeout(Duration::from_secs(20), pia.next()).await;
                match event.expect("it never came").expect("the session ended") {
                    Event::Frame(Frame::Eph { e }) if e.id == id => {
                        listed = ephemeral::files(e.meta.as_deref()).unwrap();
                        incoming = Some(Incoming::new(&listed));
                    }
                    Event::Frame(Frame::EphPiece { file, at, data, .. }) => {
                        let incoming = incoming.as_mut().expect("a piece before its message");
                        if let Piece::Whole { data, .. } = incoming.take(file, at, &data).unwrap() {
                            break data;
                        }
                    }
                    _ => {}
                }
            };
            assert_eq!(whole, sent, "strip: {strip}");
            assert_eq!(whole.windows(3).any(|w| w == b"GPS"), !strip);
            assert_eq!(listed[0].size, sent.len() as u64);
            assert_eq!(listed[0].hash, ephemeral::hash(&sent));
        }

        // Whether it went, or why it did not.
        let mut went = async |photos: &[&Vec<u8>], strip| {
            let id = say(photos, strip);
            until(&mut updates, "whether it went", |u| match u {
                Update::EphOwn { id: i, .. } if i == id => Some(Ok(())),
                Update::EphRefused { id: i, why, .. } if i == id => Some(Err(why)),
                _ => None,
            })
            .await
        };
        // The same picture twice, once what tells them apart is gone.
        let again = jpeg(&[(0xe1, b"Exif\0\0GPS 47.55 N 7.59 E")]);
        assert_eq!(
            went(&[&taken, &again], true).await,
            Err(crate::ui::i18n::t("chat.file.duplicate"))
        );
        assert_eq!(went(&[&taken, &again], false).await, Ok(()));
        // Too much together with their location data, and not without it.
        let large = |id: u8| {
            let part = vec![id; 60_000];
            let mut segments: Vec<(u8, &[u8])> = vec![(0xe2, &part); most / 2 / 60_004 - 1];
            segments.extend([(0xe1, &part[..]); 2]);
            jpeg(&segments)
        };
        let (one, two) = (large(1), large(2));
        assert!(one.len() <= most && one.len() + two.len() > most);
        assert!(went(&[&one, &two], false).await.is_err());
        assert_eq!(went(&[&one, &two], true).await, Ok(()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A guest's pictures are not sent, neither the ones chosen before nor
    /// one chosen now: the server would refuse each with a notice. Once
    /// they are a member, on the same connection, both arrive.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_guests_pictures_go_once_they_are_a_member() {
        let dir = std::env::temp_dir().join(format!("schatter-net-guest-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (url, claim) = open_server(&dir.join("one")).await;
        let mut options = Options::new(&url);
        options.claim = claim;
        let pia = Identity::generate("Pia").unwrap();
        let (mut pia, _) = Session::connect(&pia, &options).await.unwrap();
        pia.act(&Action::Guests {
            on: true,
            promote: false,
            lobby: Some("Lobby".into()),
        })
        .await
        .unwrap();
        while !matches!(
            tokio::time::timeout(Duration::from_secs(10), pia.next()).await,
            Ok(Some(Event::Frame(Frame::Ready(r)))) if r.server.guests
        ) {}

        let store = Arc::new(Store::at(&dir.join("me")).unwrap());
        let identity = store.identity("Mo").unwrap();
        let me = identity.id().to_owned();
        store.save_avatar(None, Some(&photo())).unwrap();
        // SAFETY: tests of this module set it to the same value.
        unsafe { std::env::set_var("SCHATTER_AUDIO", "null") };
        let (cmds, mut updates) = started(
            identity,
            store.clone(),
            Stage::default(),
            crate::film::Players::default(),
            Settings::default(),
            false,
        );
        cmds.send(Cmd::Connect {
            address: url.clone(),
            invite: None,
            claim: None,
            who: None,
        })
        .unwrap();
        until(&mut updates, "online, as a guest", |u| match u {
            Update::Online { ready, .. } => {
                assert!(ready.server.is_guest(ready.me.role));
                Some(())
            }
            _ => None,
        })
        .await;
        let mut band = Vec::new();
        image::DynamicImage::ImageRgb8(image::RgbImage::new(300, 100))
            .write_to(
                &mut std::io::Cursor::new(&mut band),
                image::ImageFormat::Png,
            )
            .unwrap();
        cmds.send(Cmd::SetCard {
            who: me.clone(),
            data: Some(band.clone()),
        })
        .unwrap();
        // Time enough for a refusal to come back, had anything been sent.
        let quiet = tokio::time::sleep(Duration::from_secs(1));
        tokio::pin!(quiet);
        loop {
            tokio::select! {
                () = &mut quiet => break,
                update = updates.recv() => if let Some(Update::Frame { frame, .. }) = update {
                    assert!(!matches!(*frame, Frame::Error { .. }), "{frame:?}");
                },
            }
        }
        pia.act(&Action::Role {
            user: me.clone(),
            role: schatter_core::wire::Role::Regular,
        })
        .await
        .unwrap();
        let hash = fetch::sha256_hex(&band);
        until(&mut updates, "both pictures", |u| match u {
            Update::Frame { frame, .. } => match *frame {
                Frame::Member { member } if member.id == me => (member.avatar.is_some()
                    && member.card.as_deref() == Some(hash.as_str()))
                .then_some(()),
                _ => None,
            },
            _ => None,
        })
        .await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Each server is gone to by the identity chosen for it: told so when
    /// it is added, kept for it, changed for it alone, and the first again
    /// once the other is forgotten. A key that is none of one's own goes
    /// nowhere.
    #[tokio::test(flavor = "multi_thread")]
    async fn each_server_is_gone_to_by_the_identity_chosen_for_it() {
        let dir = std::env::temp_dir().join(format!("schatter-net-selves-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (url, claim) = open_server(&dir.join("one")).await;
        let (url2, claim2) = open_server(&dir.join("two")).await;
        let store = Arc::new(Store::at(&dir.join("me")).unwrap());
        let first = store.identity("Mo").unwrap();
        let mo = first.id().to_owned();
        let other = Identity::generate("Pia").unwrap();
        let pia = other.id().to_owned();
        // SAFETY: tests of this module set it to the same value.
        unsafe { std::env::set_var("SCHATTER_AUDIO", "null") };
        let (cmds, mut updates) = started(
            first,
            store.clone(),
            Stage::default(),
            crate::film::Players::default(),
            Settings::default(),
            false,
        );
        cmds.send(Cmd::AddIdentity(other)).unwrap();
        until(&mut updates, "two identities", |u| match u {
            Update::Selves(v) if v.len() == 2 && v[1].id == pia => Some(()),
            _ => None,
        })
        .await;
        async fn online_as(updates: &mut mpsc::Receiver<Update>, what: &str) -> (Key, String) {
            until(updates, what, |u| match u {
                Update::Online { server, ready } => Some((server, ready.me.id.clone())),
                _ => None,
            })
            .await
        }
        cmds.send(Cmd::Connect {
            address: url.clone(),
            invite: None,
            claim,
            who: Some(pia.clone()),
        })
        .unwrap();
        let (one, me) = online_as(&mut updates, "the first server").await;
        assert_eq!(me, pia, "the identity chosen");
        // What both could read in encrypted channels, on this server and on
        // one that is no longer in the list.
        let (here, away) = (store.pin(&one).unwrap().unwrap(), "cd".repeat(32));
        let channels = dir.join("me").join("channels");
        let key = |server: &str, who: &str| channels.join(server).join(who).join("keys-x");
        for (server, who) in [(&here, &pia), (&here, &mo), (&away, &pia), (&away, &mo)] {
            let file = key(server, who);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "key").unwrap();
        }
        cmds.send(Cmd::Connect {
            address: url2.clone(),
            invite: None,
            claim: claim2,
            who: None,
        })
        .unwrap();
        let (two, me) = online_as(&mut updates, "the second server").await;
        assert_eq!(me, mo, "the first, where none was chosen");
        assert_eq!(store.identity_for(&one).as_deref(), Some(pia.as_str()));
        assert_eq!(store.identity_for(&two), None);
        // Kept already: nothing changes, and the window is told again.
        cmds.send(Cmd::AddIdentity(store.identity_by(&pia).unwrap()))
            .unwrap();
        until(&mut updates, "each with its server", |u| match u {
            Update::Selves(v)
                if v.len() == 2
                    && v[0].servers == [two.clone()]
                    && v[1].servers == [one.clone()] =>
            {
                Some(())
            }
            _ => None,
        })
        .await;

        // A name goes to the servers of its identity.
        cmds.send(Cmd::SetName {
            who: pia.clone(),
            name: "Pia B".into(),
        })
        .unwrap();
        until(&mut updates, "the name on the first server", |u| match u {
            Update::Frame { server, frame } if server == one => match *frame {
                Frame::Member { member } if member.id == pia && member.name == "Pia B" => Some(()),
                _ => None,
            },
            _ => None,
        })
        .await;
        assert_eq!(store.identity_by(&pia).unwrap().name, "Pia B");
        assert_eq!(store.identity("").unwrap().name, "Mo");

        // One that is not one's own is not taken: the first goes.
        cmds.send(Cmd::UseIdentity {
            server: one.clone(),
            who: "ab".repeat(32),
        })
        .unwrap();
        // Another server is changed for, and kept so.
        cmds.send(Cmd::UseIdentity {
            server: one.clone(),
            who: mo.clone(),
        })
        .unwrap();
        let (again, me) = online_as(&mut updates, "the first server again").await;
        assert_eq!((again.as_str(), me.as_str()), (one.as_str(), mo.as_str()));
        assert_eq!(store.identity_for(&one), None);

        // Forgotten: its servers go to the first.
        cmds.send(Cmd::UseIdentity {
            server: two.clone(),
            who: pia.clone(),
        })
        .unwrap();
        let (moved, me) = online_as(&mut updates, "the second as the other").await;
        assert_eq!((moved.as_str(), me.as_str()), (two.as_str(), pia.as_str()));
        cmds.send(Cmd::RemoveIdentity(pia.clone())).unwrap();
        let (back, me) = online_as(&mut updates, "the second as the first").await;
        assert_eq!((back.as_str(), me.as_str()), (two.as_str(), mo.as_str()));
        assert!(store.identities().is_empty());
        assert_eq!(store.identity_for(&two), None);
        // And what it could read goes with it, everywhere; the other's stays.
        let there = |server: &str, who: &str| key(server, who).exists();
        assert!(!there(&here, &pia) && !there(&away, &pia));
        assert!(there(&here, &mo) && there(&away, &mo));
        // The one chosen for a server is not here (its file did not open):
        // nobody goes there, the first least of all.
        store
            .set_identity_for(&two, Some(&"ab".repeat(32)))
            .unwrap();
        cmds.send(Cmd::Connect {
            address: two.clone(),
            invite: None,
            claim: None,
            who: None,
        })
        .unwrap();
        until(&mut updates, "that nobody goes", |u| match u {
            Update::Online { .. } => panic!("somebody else went"),
            Update::Status {
                server,
                status: ConnStatus::Failed { .. },
            } if server == two => Some(()),
            _ => None,
        })
        .await;
        cmds.send(Cmd::UseIdentity {
            server: two.clone(),
            who: mo.clone(),
        })
        .unwrap();
        let (back, me) = online_as(&mut updates, "the second as the first again").await;
        assert_eq!((back.as_str(), me.as_str()), (two.as_str(), mo.as_str()));
        // The first is never forgotten.
        cmds.send(Cmd::RemoveIdentity(mo.clone())).unwrap();
        cmds.send(Cmd::AddIdentity(store.identity("").unwrap()))
            .unwrap();
        until(&mut updates, "one identity", |u| match u {
            Update::Selves(v) if v.len() == 1 && v[0].id == mo => Some(()),
            _ => None,
        })
        .await;
        assert_eq!(store.identity("").unwrap().id(), mo);
        // Nor is anything of it forgotten, also by a server that is taken off
        // the list.
        cmds.send(Cmd::Remove {
            server: one.clone(),
        })
        .unwrap();
        cmds.send(Cmd::AddIdentity(store.identity("").unwrap()))
            .unwrap();
        until(&mut updates, "a server less", |u| match u {
            Update::Selves(v) if !v[0].servers.contains(&one) => Some(()),
            _ => None,
        })
        .await;
        assert!(there(&here, &mo) && there(&away, &mo));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_picture_behind_the_card_is_made_sent_and_taken_to_a_server_that_was_away() {
        let dir = std::env::temp_dir().join(format!("schatter-net-card-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (url, claim) = server(&dir.join("one")).await;
        let (url2, claim2) = server(&dir.join("two")).await;
        let store = Arc::new(Store::at(&dir.join("me")).unwrap());
        let identity = store.identity("Mo").unwrap();
        let me = identity.id().to_owned();
        // SAFETY: tests of this module set it to the same value.
        unsafe { std::env::set_var("SCHATTER_AUDIO", "null") };
        let (cmds, mut updates) = started(
            identity,
            store.clone(),
            Stage::default(),
            crate::film::Players::default(),
            Settings::default(),
            false,
        );
        cmds.send(Cmd::Connect {
            address: url.clone(),
            invite: None,
            claim,
            who: None,
        })
        .unwrap();
        let (one, limits) = until(&mut updates, "online", |u| match u {
            Update::Online { server, ready } => {
                // Nothing was decided here: nothing is sent.
                assert_eq!(ready.me.card, None);
                Some((server, ready.server.limits))
            }
            _ => None,
        })
        .await;
        assert!(limits.card > 0, "the server takes cards");

        // A square picture is cut to a band, made off the window's thread.
        let path = dir.join("square.png");
        let mut png = Vec::new();
        image::DynamicImage::ImageRgb8(image::RgbImage::from_fn(1200, 1200, |x, y| {
            image::Rgb([(x / 5) as u8, (y / 5) as u8, 90])
        }))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
        std::fs::write(&path, &png).unwrap();
        let wanted = (
            limits.card.min(256 * 1024),
            limits.card_width.min(1536),
            limits.card_height.min(512),
        );
        cmds.send(Cmd::MakeCard {
            path: path.clone(),
            limits: wanted,
        })
        .unwrap();
        let data = until(&mut updates, "the card made", |u| match u {
            Update::CardMade(made) => Some(made.expect("the card is made")),
            _ => None,
        })
        .await;
        let band = image::load_from_memory(&data).unwrap();
        assert_eq!((band.width(), band.height()), (900, 450));
        // What cannot be a band says why, and sends nothing.
        let thin = dir.join("thin.png");
        let mut line = Vec::new();
        image::DynamicImage::ImageRgb8(image::RgbImage::new(1, 1))
            .write_to(
                &mut std::io::Cursor::new(&mut line),
                image::ImageFormat::Png,
            )
            .unwrap();
        std::fs::write(&thin, &line).unwrap();
        cmds.send(Cmd::MakeCard {
            path: thin,
            limits: wanted,
        })
        .unwrap();
        let thin = until(&mut updates, "the thin one refused", |u| match u {
            Update::CardMade(made) => Some(made),
            _ => None,
        })
        .await;
        assert!(thin.is_err());

        // Sent: the server says so, and the window is shown what is kept.
        let hash = fetch::sha256_hex(&data);
        cmds.send(Cmd::SetCard {
            who: me.clone(),
            data: Some(data.clone()),
        })
        .unwrap();
        let (mut held, mut shown) = (false, None);
        until(&mut updates, "the card on the server, and shown", |u| {
            if let Update::Own {
                card: true,
                picture,
                ..
            } = &u
            {
                shown = Some(picture.as_ref().map(|p| (p.width, p.height)));
            } else if own_card(u, &one, &me).flatten().as_deref() == Some(hash.as_str()) {
                held = true;
            }
            (held && shown.is_some()).then_some(())
        })
        .await;
        // As large as the profile draws it, no larger.
        assert_eq!(shown, Some(Some((640, 320))));
        assert_eq!(store.card(None), Some(Some(data.clone())));

        // A server that was away is brought to it when it says who we are.
        cmds.send(Cmd::Connect {
            address: url2.clone(),
            invite: None,
            claim: claim2,
            who: None,
        })
        .unwrap();
        let two = until(&mut updates, "the second online", |u| match u {
            Update::Online { server, .. } if server != one => Some(server),
            _ => None,
        })
        .await;
        until(&mut updates, "the card on the second", |u| {
            own_card(u, &two, &me).filter(|c| c.as_deref() == Some(hash.as_str()))
        })
        .await;

        // Taken away, on both; and kept so.
        cmds.send(Cmd::SetCard {
            who: me.clone(),
            data: None,
        })
        .unwrap();
        let mut gone = std::collections::HashSet::new();
        until(&mut updates, "the card gone from both", |u| {
            let Update::Frame { server, .. } = &u else {
                return None;
            };
            let server = server.clone();
            if own_card(u, &server, &me) == Some(None) {
                gone.insert(server);
            }
            (gone.len() == 2).then_some(())
        })
        .await;
        // A picture of oneself kept here is shown too, whatever a server
        // holds.
        cmds.send(Cmd::SetAvatar {
            who: me.clone(),
            data: Some(photo()),
        })
        .unwrap();
        let shown_face = until(&mut updates, "one's picture shown", |u| match u {
            Update::Own {
                card: false,
                picture: Some(p),
                ..
            } => Some((p.width, p.height)),
            _ => None,
        })
        .await;
        assert_eq!(shown_face, (64, 48));
        assert_eq!(store.card(None), Some(None));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_file_goes_up_with_a_message_and_comes_back_as_it_was_signed() {
        let dir = std::env::temp_dir().join(format!("schatter-net-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (url, claim) = server(&dir).await;
        let store = Arc::new(Store::at(&dir.join("me")).unwrap());
        let identity = store.identity("Mo").unwrap();
        // No sound card: none is needed for files.
        // SAFETY: tests of this module set it to the same value.
        unsafe { std::env::set_var("SCHATTER_AUDIO", "null") };
        let (cmds, mut updates) = started(
            identity,
            store,
            Stage::default(),
            crate::film::Players::default(),
            Settings::default(),
            false,
        );
        cmds.send(Cmd::Connect {
            address: url.clone(),
            invite: None,
            claim,
            who: None,
        })
        .unwrap();
        let (server_key, channel) = until(&mut updates, "online", |u| match u {
            Update::Online { server, ready } => Some((
                server,
                ready
                    .channels
                    .iter()
                    .find(|c| c.kind == schatter_core::wire::ChannelKind::Text)
                    .unwrap()
                    .id
                    .clone(),
            )),
            _ => None,
        })
        .await;

        let path = dir.join("photo.png");
        std::fs::write(&path, photo()).unwrap();
        cmds.send(Cmd::Upload(Upload {
            local: 7,
            server: server_key.clone(),
            channel: channel.clone(),
            path,
            strip_location: true,
        }))
        .unwrap();
        let meta = until(&mut updates, "the upload", |u| match u {
            Update::Upload {
                local: 7,
                progress: Progress::Done(meta),
            } => Some(meta),
            Update::Upload {
                progress: Progress::Failed(why),
                ..
            } => panic!("the upload failed: {why}"),
            _ => None,
        })
        .await;
        assert_eq!(
            (meta.m.as_str(), meta.w, meta.ht),
            ("image/png", Some(64), Some(48))
        );
        assert!(meta.t.is_some(), "a picture has a thumbnail");

        let id = schatter_core::new_id().unwrap();
        let files = serde_json::json!({ "files": [meta] }).to_string();
        cmds.send(Cmd::Say {
            server: server_key.clone(),
            channel: channel.clone(),
            id: id.clone(),
            text: "the harbour".into(),
            meta: Some(files),
        })
        .unwrap();
        let message = until(&mut updates, "the message", |u| match u {
            Update::Frame { frame, .. } => match *frame {
                Frame::Message { m } if m.id == id => Some(m),
                _ => None,
            },
            _ => None,
        })
        .await;
        assert!(message.verified);
        assert_eq!(message.files.len(), 1);
        assert_eq!(message.files[0].h, meta.h);

        // The thumbnail comes back, checked against the signed hash.
        let thumb = meta.t.clone().unwrap();
        cmds.send(Cmd::Fetch(Wanted::Thumb {
            server: server_key.clone(),
            hash: thumb,
        }))
        .unwrap();
        let picture = until(&mut updates, "the thumbnail", |u| match u {
            Update::Picture { picture, .. } => Some(picture),
            _ => None,
        })
        .await;
        assert!(picture.is_some(), "the thumbnail is a picture");

        // The file itself, saved: without where it was made.
        let saved = dir.join("saved.png");
        cmds.send(Cmd::Download {
            server: server_key.clone(),
            hash: meta.h.clone(),
            name: meta.n.clone(),
            size: meta.s,
            to: saved.clone(),
        })
        .unwrap();
        let error = until(&mut updates, "the download", |u| match u {
            Update::Saved { error, .. } => Some(error),
            _ => None,
        })
        .await;
        assert_eq!(error, None);
        let back = std::fs::read(&saved).unwrap();
        assert_eq!(fetch::sha256_hex(&back), meta.h);
        assert!(
            !back.windows(8).any(|w| w == b"Location"),
            "where it was made is gone"
        );
        assert!(image::load_from_memory(&back).is_ok());

        // To open it, it is kept in the program's folder, as the picture
        // it is, whatever its name says; the one kept before goes.
        let opened = dir.join("me").join(OPENED);
        for (name, file) in [(meta.n.clone(), "photo.png"), ("run.exe".into(), "run.png")] {
            cmds.send(Cmd::OpenPicture {
                server: server_key.clone(),
                hash: meta.h.clone(),
                name,
                size: meta.s,
            })
            .unwrap();
            let got = until(&mut updates, "the picture to open", |u| match u {
                Update::Opened { got, .. } => Some(got),
                _ => None,
            })
            .await;
            assert_eq!(got, Ok(opened.join(file)));
            let kept: Vec<_> = std::fs::read_dir(&opened)
                .unwrap()
                .map(|e| e.unwrap().file_name())
                .collect();
            assert_eq!(kept, [file], "the last one only");
            assert_eq!(
                fetch::sha256_hex(&std::fs::read(opened.join(file)).unwrap()),
                meta.h
            );
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&opened).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700, "the folder is the person's alone");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Only what begins as a picture is kept to be opened: a server that
    /// names a program a picture hands nothing to the system.
    #[test]
    fn what_is_opened_must_be_a_picture_by_its_bytes() {
        assert_eq!(picture_kind(b"\x89PNG\r\n\x1a\n...."), Some("png"));
        assert_eq!(picture_kind(&[0xff, 0xd8, 0xff, 0xe0]), Some("jpg"));
        assert_eq!(picture_kind(b"GIF89a.."), Some("gif"));
        assert_eq!(picture_kind(b"RIFF\0\0\0\0WEBPVP8 "), Some("webp"));
        for not in [
            &b""[..],
            b"MZ\x90\0",
            b"#!/bin/sh\n",
            b"<svg>",
            b"RIFF\0\0\0\0WAVE",
            b"\x89PN",
        ] {
            assert_eq!(picture_kind(not), None, "{not:?}");
        }
        let dir = std::env::temp_dir().join(format!("schatter-opened-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(
            keep_to_open(&dir, "photo.png", b"MZ\x90\0this is a program"),
            Err("the file is not a picture".into())
        );
        assert!(!dir.exists(), "nothing is written for what is not one");
        // A name that would climb out of the folder stays in it.
        let kept = keep_to_open(&dir, "../../evil.sh", b"GIF89a..").unwrap();
        assert_eq!(kept.parent(), Some(dir.as_path()));
        assert_eq!(kept.extension().and_then(|e| e.to_str()), Some("gif"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

// fix-08: native networking. Each test fails without its fix.
#[cfg(test)]
mod fix_08 {
    use super::*;
    use clap::Parser;
    use schatter_server::config::Config;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::atomic::AtomicUsize;

    pub(super) fn scratch(what: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("schatter-fix08-{what}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    pub(super) async fn server(dir: &std::path::Path) -> (std::net::SocketAddr, Option<String>) {
        let args = [
            "schatter".to_owned(),
            "--listen=127.0.0.1:0".to_owned(),
            "--voice-port=0".to_owned(),
            "--voice-ip=127.0.0.1".to_owned(),
            format!("--data-dir={}", dir.display()),
            "--guest-mode=off".to_owned(),
        ];
        let server = schatter_server::Server::bind(Config::parse_from(args))
            .await
            .unwrap();
        let (addr, claim) = (server.addr, server.claim_token.clone());
        tokio::spawn(async move {
            let _ = server.serve(std::future::pending::<()>()).await;
        });
        (addr, claim)
    }

    pub(super) fn worker_alone(dir: &std::path::Path, updates: mpsc::Sender<Update>) -> Worker {
        let store = Arc::new(Store::at(dir).unwrap());
        let identity = store.identity("Mo").unwrap();
        // SAFETY: every test of this binary that sets it sets it to this.
        unsafe { std::env::set_var("SCHATTER_AUDIO", "null") };
        Worker::new(
            identity,
            store,
            Stage::default(),
            crate::film::Players::default(),
            Settings::default(),
            false,
            updates,
        )
    }

    fn thread(dir: &std::path::Path) -> (mpsc::UnboundedSender<Cmd>, mpsc::Receiver<Update>) {
        let store = Arc::new(Store::at(dir).unwrap());
        let identity = store.identity("Mo").unwrap();
        // SAFETY: as above.
        unsafe { std::env::set_var("SCHATTER_AUDIO", "null") };
        started(
            identity,
            store,
            Stage::default(),
            crate::film::Players::default(),
            Settings::default(),
            false,
        )
    }

    /// A proxy in front of `upstream`: plain requests pass; a WebSocket is
    /// passed on and, with `cut`, closed that long after it came up; while
    /// `deaf` is set, what the client sends is no longer read.
    fn proxy(
        upstream: std::net::SocketAddr,
        cut: Option<Duration>,
        deaf: Arc<AtomicBool>,
        sockets: Arc<AtomicUsize>,
    ) -> std::net::SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for client in listener.incoming().map_while(Result::ok) {
                let (deaf, sockets) = (deaf.clone(), sockets.clone());
                std::thread::spawn(move || {
                    let mut client = client;
                    let mut first = vec![0u8; 16 * 1024];
                    let Ok(n) = client.read(&mut first) else {
                        return;
                    };
                    let websocket = String::from_utf8_lossy(&first[..n])
                        .to_ascii_lowercase()
                        .contains("upgrade: websocket");
                    if websocket {
                        sockets.fetch_add(1, Ordering::SeqCst);
                    }
                    let Ok(mut up) = TcpStream::connect(upstream) else {
                        return;
                    };
                    if up.write_all(&first[..n]).is_err() {
                        return;
                    }
                    let (mut c2, mut u2) = (client.try_clone().unwrap(), up.try_clone().unwrap());
                    std::thread::spawn(move || {
                        let _ = std::io::copy(&mut u2, &mut c2);
                        let _ = c2.shutdown(std::net::Shutdown::Both);
                    });
                    if let (true, Some(cut)) = (websocket, cut) {
                        let (c3, u3) = (client.try_clone().unwrap(), up.try_clone().unwrap());
                        std::thread::spawn(move || {
                            std::thread::sleep(cut);
                            let _ = c3.shutdown(std::net::Shutdown::Both);
                            let _ = u3.shutdown(std::net::Shutdown::Both);
                        });
                    }
                    let mut buf = vec![0u8; 16 * 1024];
                    loop {
                        while websocket && deaf.load(Ordering::SeqCst) {
                            std::thread::sleep(Duration::from_millis(20));
                        }
                        match client.read(&mut buf) {
                            Ok(0) | Err(_) => break,
                            Ok(n) => {
                                if up.write_all(&buf[..n]).is_err() {
                                    break;
                                }
                            }
                        }
                    }
                    let _ = up.shutdown(std::net::Shutdown::Both);
                });
            }
        });
        addr
    }

    async fn online(updates: &mut mpsc::Receiver<Update>, within: Duration) -> Box<Ready> {
        let deadline = tokio::time::Instant::now() + within;
        loop {
            match tokio::time::timeout_at(deadline, updates.recv()).await {
                Ok(Some(Update::Online { ready, .. })) => return ready,
                Ok(Some(_)) => {}
                _ => panic!("never online"),
            }
        }
    }

    // ---------------------------------------------------------- R12-2, R12-11

    // ------------------------------------------------------------- R12-3

    // ------------------------------------------------------------- R13-3

    // ------------------------------------------------------------- R13-4

    #[test]
    fn r13_4_opus_is_decoded_no_faster_than_it_plays() {
        assert_eq!(opus_ms(&[]), 120.0);
        assert_eq!(opus_ms(&[31 << 3]), 20.0);
        assert_eq!(opus_ms(&[(1 << 3) | 1]), 40.0);
        assert_eq!(opus_ms(&[(31 << 3) | 3, 6]), 120.0);
        assert_eq!(opus_ms(&[(31 << 3) | 3, 63]), 120.0);
        let t0 = Instant::now();
        // Ten seconds of 120 ms packets, within 100 ms.
        let mut budget = AudioBudget::new(t0);
        let big = [(31u8 << 3) | 3, 6, 0, 0];
        let taken = (0..84u64)
            .filter(|i| budget.take(t0 + Duration::from_micros(i * 1190), &big))
            .count();
        assert!(taken * 120 <= 500 + 150 + 120, "{taken} packets decoded");
        // Someone who speaks, 20 ms every 20 ms with some jitter: all of it.
        let mut budget = AudioBudget::new(t0);
        let small = [31u8 << 3, 0, 0];
        let taken = (0..500u64)
            .filter(|i| {
                let jitter = if i % 10 == 0 { 40 } else { 0 };
                budget.take(t0 + Duration::from_millis(i * 20 + jitter), &small)
            })
            .count();
        assert_eq!(taken, 500);
    }

    // ------------------------------------------------- the soundboard

    /// Nothing of a person is passed on while they are silenced, so the
    /// microphone is not taken and a sound that plays stops; it comes
    /// back with the right to speak.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_silenced_person_takes_no_microphone_and_plays_no_sound() {
        let dir = scratch("silenced");
        let (tx, _rx) = mpsc::channel(UPDATES);
        let mut worker = worker_alone(&dir, tx);
        worker.capture();
        assert!(worker.mic_on.load(Ordering::Relaxed), "open to begin with");
        worker.board.lock().unwrap().extend([0.5f32; 4800]);
        worker.playing = Some("a sound".into());
        worker.command(Cmd::Silenced(true)).await;
        assert!(!worker.mic_on.load(Ordering::Relaxed), "the microphone");
        assert!(worker.board.lock().unwrap().is_empty(), "the sound");
        assert!(worker.playing.is_none());
        // Told again, nothing changes; lifted, the microphone is back.
        worker.command(Cmd::Silenced(true)).await;
        assert!(!worker.mic_on.load(Ordering::Relaxed));
        worker.command(Cmd::Silenced(false)).await;
        assert!(worker.mic_on.load(Ordering::Relaxed));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A new volume reaches what plays, whatever number it comes as.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_volume_of_the_soundboard_reaches_a_sound_that_plays() {
        let dir = scratch("soundvolume");
        let (tx, _rx) = mpsc::channel(UPDATES);
        let mut worker = worker_alone(&dir, tx);
        let loud = |w: &Worker| f32::from_bits(w.board_volume.load(Ordering::Relaxed));
        worker.board.lock().unwrap().extend([0.5f32; 960]);
        worker.command(Cmd::SoundVolume(0.25)).await;
        assert_eq!(loud(&worker), 0.25);
        // What waits to be sent is the sound itself: the volume is taken
        // as it goes out.
        assert!(worker.board.lock().unwrap().iter().all(|s| *s == 0.5));
        worker.command(Cmd::SoundVolume(0.0)).await;
        assert_eq!(loud(&worker), 0.0, "below a tenth, down to silence");
        worker.command(Cmd::SoundVolume(7.0)).await;
        assert_eq!(loud(&worker), 1.0);
        worker.command(Cmd::SoundVolume(f32::NAN)).await;
        assert_eq!(loud(&worker), 0.0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What a viewer can show is read from their list as the web client
    /// reads it, and the share goes on in what all of them can show.
    #[test]
    fn a_share_goes_on_in_what_every_viewer_can_show() {
        let list = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let named = |a: &[&str]| Codecs::named(&list(a));
        let (h264, vp8) = (Codecs(1), Codecs(2));
        // As a server names them.
        assert_eq!(named(&["VP8", "H264 42e01f 1"]), Codecs::ALL);
        assert_eq!(named(&["h264 42E01F 1", "vp8"]), Codecs::ALL);
        assert_eq!(named(&["VP8"]), vp8);
        assert_eq!(named(&["H264 42e01f 1"]), h264);
        // Constrained baseline in packetization mode 1, and nothing else.
        assert_eq!(
            named(&["H264 42001f 1", "H264 640c1f 1", "H264 42e01f 0"]),
            Codecs(0)
        );
        assert_eq!(named(&["H264 42e0 1x"]), h264);
        assert_eq!(named(&["H264 42e01f x1"]), Codecs(0));
        assert_eq!(named(&["H264"]), Codecs(0));
        assert_eq!(
            named(&["H2645 42e01f 1", "VP80", "", " VP8", "VP9"]),
            Codecs(0)
        );
        assert_eq!(
            named(&["H264 \u{e9}\u{e9}\u{e9} 1", "H264 42e\u{e9} 1"]),
            Codecs(0)
        );
        assert_eq!(named(&[]), Codecs(0));
        // H.264 first, VP8 when that is all that is left.
        assert_eq!(Codecs::ALL.best(), Some(VideoCodec::H264));
        assert_eq!(vp8.best(), Some(VideoCodec::Vp8));
        assert_eq!(Codecs(0).best(), None);
        // A viewer without H.264: VP8 for all. Then one who takes only
        // H.264 (a program of before): nothing left, and the share stays
        // in VP8 for those who see it.
        let have = Codecs::ALL.and(named(&["VP8"]));
        assert_eq!(have.best(), Some(VideoCodec::Vp8));
        assert_eq!(have.and(named(&["H264 42e01f 1"])).best(), None);
    }

    /// A share starts as the web client's does: in its own choice where
    /// the server ranks codecs (`codecs`), and in the first of the offer
    /// that it sends where it does not.
    #[test]
    fn a_share_starts_in_the_offers_first_codec_where_the_server_ranks_none() {
        let vp8 = Codecs(2);
        let first = Some(VideoCodec::Vp8);
        assert_eq!(share_codec(true, Codecs::ALL, first), VideoCodec::H264);
        assert_eq!(share_codec(true, vp8, None), VideoCodec::Vp8);
        assert_eq!(share_codec(true, Codecs(0), first), VideoCodec::H264);
        assert_eq!(share_codec(false, Codecs::ALL, first), VideoCodec::Vp8);
        let h264 = Some(VideoCodec::H264);
        assert_eq!(share_codec(false, vp8, h264), VideoCodec::H264);
        assert_eq!(share_codec(false, Codecs::ALL, None), VideoCodec::H264);
    }

    /// Which words a call that could not be joined is told in.
    #[test]
    fn a_call_that_cannot_be_joined_is_told_in_the_web_clients_words() {
        use crate::ui::i18n::t;
        assert_eq!(join_notice(&Error::Closed), t("voice.err.notConnected"));
        assert_eq!(
            join_notice(&Error::Timeout("voice")),
            t("voice.err.connectFailed")
        );
        assert_eq!(
            join_notice(&Error::Network("x".into())),
            t("voice.err.connectFailed")
        );
        assert_eq!(join_notice(&Error::Voice("x".into())), t("voice.err.setup"));
        let said = Error::Refused {
            code: "no_access".into(),
            message: "You may not.".into(),
        };
        assert_eq!(join_notice(&said), "You may not.");
    }

    // ------------------------------------------------------------- R12-12

    #[test]
    fn r12_12_statuses_outlast_notices_while_the_window_takes_nothing() {
        let dir = scratch("untold");
        let (tx, _rx) = mpsc::channel(1);
        let worker = worker_alone(&dir, tx);
        worker.tell(Update::Notice("fills the queue".into()));
        worker.tell(Update::Status {
            server: "http://a".into(),
            status: ConnStatus::Online,
        });
        worker.tell(Update::Upload {
            local: 7,
            progress: Progress::Failed("x".into()),
        });
        for n in 0..2000 {
            worker.tell(Update::Notice(format!("{n}")));
        }
        let untold = worker.untold.borrow();
        assert!(untold.len() <= UNTOLD_KEPT);
        assert!(untold.iter().any(|u| matches!(u, Update::Status { .. })));
        assert!(
            untold
                .iter()
                .any(|u| matches!(u, Update::Upload { local: 7, .. }))
        );
        drop(untold);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ------------------------------------------------------------- R12-7

    /// A server that lets one in and closes at once is tried again ever
    /// more slowly: 1, 2, 4 … seconds, not once a second.
    #[tokio::test(flavor = "multi_thread")]
    async fn r12_7_a_server_that_closes_at_once_is_tried_ever_more_slowly() {
        let dir = scratch("backoff");
        let (real, claim) = server(&dir.join("server")).await;
        let sockets = Arc::new(AtomicUsize::new(0));
        let proxy = proxy(
            real,
            Some(Duration::from_millis(300)),
            Arc::default(),
            sockets.clone(),
        );
        let (cmds, mut updates) = thread(&dir.join("me"));
        cmds.send(Cmd::Connect {
            address: format!("http://{proxy}"),
            invite: None,
            claim,
            who: None,
        })
        .unwrap();
        online(&mut updates, Duration::from_secs(20)).await;
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(12) {
            let _ = tokio::time::timeout(Duration::from_millis(100), updates.recv()).await;
        }
        let made = sockets.load(Ordering::SeqCst);
        drop(cmds);
        let _ = std::fs::remove_dir_all(&dir);
        // 1 + 2 + 4 seconds (each ±25 %) and the first: about 4 in 12 s.
        assert!(made <= 6, "{made} connections in 12 s");
    }

    // ------------------------------------------------------------- R12-5

    /// One server that stops reading holds up only what goes to it: what
    /// another server says still comes through at once.
    #[tokio::test(flavor = "multi_thread")]
    async fn r12_5_a_server_that_stops_reading_holds_up_no_other() {
        let dir = scratch("deaf");
        let (a, a_claim) = server(&dir.join("a")).await;
        let (b, b_claim) = server(&dir.join("b")).await;
        let deaf = Arc::new(AtomicBool::new(false));
        let b = proxy(b, None, deaf.clone(), Arc::default());
        let (cmds, mut updates) = thread(&dir.join("me"));
        let channel_of = |ready: &Ready| {
            ready
                .channels
                .iter()
                .find(|c| c.kind == schatter_core::wire::ChannelKind::Text)
                .unwrap()
                .id
                .clone()
        };
        let (a_key, b_key) = (format!("http://{a}"), format!("http://{b}"));
        cmds.send(Cmd::Connect {
            address: a_key.clone(),
            invite: None,
            claim: a_claim,
            who: None,
        })
        .unwrap();
        let a_channel = channel_of(&*online(&mut updates, Duration::from_secs(20)).await);
        cmds.send(Cmd::Connect {
            address: b_key.clone(),
            invite: None,
            claim: b_claim,
            who: None,
        })
        .unwrap();
        let b_channel = channel_of(&*online(&mut updates, Duration::from_secs(20)).await);
        // B stops reading; far more is sent to it than its queue and the
        // connection's buffers hold.
        deaf.store(true, Ordering::SeqCst);
        let text = "x".repeat(32 * 1024);
        for _ in 0..800 {
            cmds.send(Cmd::Say {
                server: b_key.clone(),
                channel: b_channel.clone(),
                id: schatter_core::new_id().unwrap(),
                text: text.clone(),
                meta: None,
            })
            .unwrap();
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
        let id = schatter_core::new_id().unwrap();
        cmds.send(Cmd::Say {
            server: a_key.clone(),
            channel: a_channel,
            id: id.clone(),
            text: "still here".into(),
            meta: None,
        })
        .unwrap();
        let asked = Instant::now();
        // The person's own 800 messages of 32 kB are a few seconds of work
        // on this thread; a server that holds it up is 70.
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        let mut refused = 0;
        let came = loop {
            match tokio::time::timeout_at(deadline, updates.recv()).await {
                Ok(Some(Update::Frame { server, frame })) if server == a_key => {
                    if matches!(&*frame, Frame::Message { m } if m.id == id) {
                        break true;
                    }
                }
                Ok(Some(Update::NotSent { server, .. })) if server == b_key => refused += 1,
                Ok(Some(_)) => {}
                _ => break false,
            }
        };
        eprintln!(
            "R12-5: server A's message came: {came}, after {:?}; refused for B: {refused}",
            asked.elapsed()
        );
        deaf.store(false, Ordering::SeqCst);
        drop(cmds);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(
            refused > 0,
            "server B never stopped taking: the test tests nothing"
        );
        assert!(came, "server A's message did not come within 10 s");
    }

    /// Waits for the call on `server` to be connected.
    async fn connected(updates: &mut mpsc::Receiver<Update>, server: &str) -> bool {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
        loop {
            match tokio::time::timeout_at(deadline, updates.recv()).await {
                Ok(Some(Update::Voice(status)))
                    if status.connected && status.server.as_deref() == Some(server) =>
                {
                    return true;
                }
                Ok(Some(_)) => {}
                _ => return false,
            }
        }
    }

    /// Other sound devices are taken in the call that runs: it is not
    /// left and joined again, as it was before.
    #[tokio::test(flavor = "multi_thread")]
    async fn other_sound_devices_are_taken_in_the_call_that_runs() {
        use schatter_core::wire::ChannelKind;
        let dir = scratch("devices-in-call");
        let (a, claim) = server(&dir.join("a")).await;
        let (cmds, mut updates) = thread(&dir.join("me"));
        let key = format!("http://{a}");
        cmds.send(Cmd::Connect {
            address: key.clone(),
            invite: None,
            claim,
            who: None,
        })
        .unwrap();
        let ready = online(&mut updates, Duration::from_secs(20)).await;
        let me = ready.me.id.clone();
        let voice = ready
            .channels
            .iter()
            .find(|c| c.kind == ChannelKind::Voice)
            .unwrap()
            .id
            .clone();
        cmds.send(Cmd::JoinVoice {
            server: key.clone(),
            channel: voice.clone(),
        })
        .unwrap();
        assert!(connected(&mut updates, &key).await, "no call");
        while updates.try_recv().is_ok() {}
        // Chosen again and again, as someone going through the list does.
        for n in 0..5 {
            cmds.send(Cmd::Devices {
                input: format!("microphone {n}"),
                output: format!("speakers {n}"),
            })
            .unwrap();
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
        cmds.send(Cmd::Devices {
            input: String::new(),
            output: String::new(),
        })
        .unwrap();
        // The call is still the one it was, and does what it is told: the
        // server says this side is muted in it, and never said it left.
        cmds.send(Cmd::SetMuted(true)).unwrap();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
        let mut muted = false;
        while !muted {
            match tokio::time::timeout_at(deadline, updates.recv()).await {
                Ok(Some(Update::Voice(status))) => {
                    assert!(status.connected, "the call was left: {status:?}");
                    assert_eq!(status.channel.as_deref(), Some(voice.as_str()));
                }
                Ok(Some(Update::Frame { frame, .. })) => {
                    if let Frame::VoiceState { state } = &*frame
                        && state.user == me
                    {
                        assert_eq!(
                            state.channel.as_deref(),
                            Some(voice.as_str()),
                            "the server saw the call left"
                        );
                        muted = state.muted;
                    }
                }
                Ok(Some(_)) => {}
                _ => panic!("the call no longer does what it is told"),
            }
        }
        drop(cmds);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Another identity goes to the server while the first is in a call
    /// there: the first is out of the voice channel, for everyone, and is
    /// not left sitting in it (reported from use, 2026-12-25).
    #[tokio::test(flavor = "multi_thread")]
    async fn whoever_is_changed_in_a_call_is_out_of_the_voice_channel() {
        use schatter_core::wire::ChannelKind;
        let dir = scratch("identity-in-call");
        let (url, claim) = super::tests::open_server(&dir.join("one")).await;
        let store = Arc::new(Store::at(&dir.join("me")).unwrap());
        let first = store.identity("Mo").unwrap();
        let mo = first.id().to_owned();
        let other = Identity::generate("Pia").unwrap();
        let pia = other.id().to_owned();
        // SAFETY: tests of this module set it to the same value.
        unsafe { std::env::set_var("SCHATTER_AUDIO", "null") };
        let (cmds, mut updates) = started(
            first,
            store,
            Stage::default(),
            crate::film::Players::default(),
            Settings::default(),
            false,
        );
        cmds.send(Cmd::Connect {
            address: url.clone(),
            invite: None,
            claim,
            who: None,
        })
        .unwrap();
        let ready = online(&mut updates, Duration::from_secs(20)).await;
        let voice = ready
            .channels
            .iter()
            .find(|c| c.kind == ChannelKind::Voice)
            .unwrap()
            .id
            .clone();
        cmds.send(Cmd::AddIdentity(other)).unwrap();
        // Someone else on the server, who sees who is in the channel.
        let watcher = Identity::generate("Wim").unwrap();
        let (mut seen, _) =
            schatter_core::Session::connect(&watcher, &schatter_core::Options::new(&url))
                .await
                .unwrap();
        let mut here = (mo.clone(), pia.clone());
        // Several times: in a call, and while it is still being joined.
        for round in 0..12 {
            cmds.send(Cmd::JoinVoice {
                server: url.clone(),
                channel: voice.clone(),
            })
            .unwrap();
            if round % 3 != 2 {
                assert!(connected(&mut updates, &url).await, "no call");
            }
            // Both ways there are: "use here", and the server added again
            // as someone else.
            cmds.send(if round % 2 == 0 {
                Cmd::UseIdentity {
                    server: url.clone(),
                    who: here.1.clone(),
                }
            } else {
                Cmd::Connect {
                    address: url.clone(),
                    invite: None,
                    claim: None,
                    who: Some(here.1.clone()),
                }
            })
            .unwrap();
            let ready = online(&mut updates, Duration::from_secs(20)).await;
            assert_eq!(ready.me.id, here.1);
            let mut state = schatter_core::State::new((*ready).clone());
            // As the window has it, two seconds on.
            let until = tokio::time::Instant::now() + Duration::from_secs(2);
            while let Ok(update) = tokio::time::timeout_at(until, updates.recv()).await {
                if let Some(Update::Frame { frame, .. }) = update {
                    state.apply(&frame);
                }
            }
            let left: Vec<_> = state.voices_in(&voice).map(|v| v.user.clone()).collect();
            assert_eq!(left, Vec::<String>::new(), "round {round}: still in voice");
            here = (here.1, here.0);
        }
        // And for the other, who saw each come and go.
        let mut inside = std::collections::BTreeSet::new();
        while let Ok(Some(event)) =
            tokio::time::timeout(Duration::from_millis(500), seen.next()).await
        {
            if let schatter_core::Event::Frame(Frame::VoiceState { state }) = event {
                if state.channel.is_some() {
                    inside.insert(state.user);
                } else {
                    inside.remove(&state.user);
                }
            }
        }
        assert!(inside.is_empty(), "still in voice for another: {inside:?}");
        drop(cmds);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Passes everything on to `upstream`, until what is returned with
    /// its address is called: that cuts every connection there is.
    fn cuttable(upstream: std::net::SocketAddr) -> (std::net::SocketAddr, impl Fn()) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let open = Arc::new(std::sync::Mutex::new(Vec::<TcpStream>::new()));
        let all = open.clone();
        std::thread::spawn(move || {
            for client in listener.incoming().map_while(Result::ok) {
                let Ok(up) = TcpStream::connect(upstream) else {
                    continue;
                };
                for (from, to) in [(&client, &up), (&up, &client)] {
                    let (mut from, mut to) = (from.try_clone().unwrap(), to.try_clone().unwrap());
                    std::thread::spawn(move || {
                        let _ = std::io::copy(&mut from, &mut to);
                        let _ = to.shutdown(std::net::Shutdown::Both);
                    });
                }
                all.lock().unwrap().extend([client, up]);
            }
        });
        (addr, move || {
            for stream in open.lock().unwrap().drain(..) {
                let _ = stream.shutdown(std::net::Shutdown::Both);
            }
        })
    }

    /// A share that runs takes a new size without being begun again, and
    /// goes on in the call that follows a call made again; what it looks
    /// at differently, it looks at afresh.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs a screen: e2e.sh runs it"]
    async fn a_share_follows_its_settings_and_outlives_its_call() {
        use schatter_core::wire::ChannelKind;
        let dir = scratch("share-kept");
        let (a, claim) = server(&dir.join("a")).await;
        let (a, cut) = cuttable(a);
        let (cmds, mut updates) = thread(&dir.join("me"));
        let key = format!("http://{a}");
        cmds.send(Cmd::Connect {
            address: key.clone(),
            invite: None,
            claim,
            who: None,
        })
        .unwrap();
        let ready = online(&mut updates, Duration::from_secs(20)).await;
        let voice = ready
            .channels
            .iter()
            .find(|c| c.kind == ChannelKind::Voice)
            .unwrap()
            .id
            .clone();
        cmds.send(Cmd::JoinVoice {
            server: key.clone(),
            channel: voice,
        })
        .unwrap();
        assert!(connected(&mut updates, &key).await, "no call");
        // Pictures no wider than `width`, within 20 s.
        async fn shared(updates: &mut mpsc::Receiver<Update>, width: u32) -> Option<ShareStats> {
            let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
            loop {
                match tokio::time::timeout_at(deadline, updates.recv()).await {
                    Ok(Some(Update::Share(Some(stats))))
                        if stats.width <= width && stats.mbit > 0.0 =>
                    {
                        return Some(stats);
                    }
                    Ok(Some(_)) => {}
                    _ => return None,
                }
            }
        }
        let options = |width, pointer| ShareOptions {
            max: (width, width),
            fps: 15,
            pointer,
            ..ShareOptions::default()
        };
        let before = SHARES.load(Ordering::SeqCst);
        cmds.send(Cmd::ShareOptions(options(800, true))).unwrap();
        cmds.send(Cmd::Share(true)).unwrap();
        let first = shared(&mut updates, 800).await.expect("no share");
        assert!(first.width > 400, "{first:?}");
        assert_eq!(SHARES.load(Ordering::SeqCst), before + 1);
        // A smaller size: the same share sends it.
        cmds.send(Cmd::ShareOptions(options(400, true))).unwrap();
        let smaller = shared(&mut updates, 400).await.expect("not tuned");
        assert_eq!(SHARES.load(Ordering::SeqCst), before + 1, "{smaller:?}");
        // Other programs to be heard: the same share again.
        cmds.send(Cmd::ShareOptions(ShareOptions {
            programs: Some(vec!["a player".into()]),
            ..options(400, true)
        }))
        .unwrap();
        shared(&mut updates, 400).await.expect("no share after it");
        assert_eq!(SHARES.load(Ordering::SeqCst), before + 1);
        // The call is made again (the connection to its server broke):
        // the share goes on in the next one.
        cut();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
        loop {
            match tokio::time::timeout_at(deadline, updates.recv()).await {
                Ok(Some(Update::Voice(status))) if !status.connected => break,
                Ok(Some(_)) => {}
                _ => panic!("the call was not made again"),
            }
        }
        assert!(connected(&mut updates, &key).await, "no second call");
        // What was still waiting from the first call is past by now.
        while updates.try_recv().is_ok() {}
        shared(&mut updates, 400)
            .await
            .expect("no share in the second call");
        assert_eq!(SHARES.load(Ordering::SeqCst), before + 1);
        // Without the pointer: looked at afresh, in the slots it has.
        cmds.send(Cmd::ShareOptions(options(400, false))).unwrap();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        while SHARES.load(Ordering::SeqCst) == before + 1 {
            assert!(
                tokio::time::Instant::now() < deadline,
                "not looked at afresh"
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        shared(&mut updates, 400).await.expect("no share after it");
        // Told to ask for the screen again while it is shared: at once,
        // not only the next time (reported from use, 2026-12-25).
        let before = SHARES.load(Ordering::SeqCst);
        cmds.send(Cmd::AskScreen).unwrap();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        while SHARES.load(Ordering::SeqCst) == before {
            assert!(tokio::time::Instant::now() < deadline, "not asked again");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        shared(&mut updates, 400)
            .await
            .expect("no share once asked");
        cmds.send(Cmd::Share(false)).unwrap();
    }

    /// A share watched by someone who cannot show H.264 (here a client
    /// of the core that takes VP8 alone): the server says so to the
    /// sharer, the share goes on in VP8 without new slots, and what that
    /// viewer is sent decodes into pictures of the screen.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs a screen: e2e.sh runs it"]
    async fn a_share_goes_to_vp8_for_a_viewer_who_cannot_show_h264() {
        use schatter_core::wire::ChannelKind;
        let dir = scratch("share-vp8");
        let (addr, claim) = server(&dir.join("server")).await;
        let key = format!("http://{addr}");
        // Pia owns the server and invites Mo, who is this program.
        let pia_id = crate::store::Store::at(&dir.join("pia"))
            .unwrap()
            .identity("Pia")
            .unwrap();
        let mut options = Options::new(&key);
        options.claim = claim;
        let (mut pia, ready) = Session::connect(&pia_id, &options).await.unwrap();
        let voice = ready
            .channels
            .iter()
            .find(|c| c.kind == ChannelKind::Voice)
            .unwrap()
            .id
            .clone();
        pia.act(&Action::InviteCreate {
            max_uses: None,
            expires_in: None,
        })
        .await
        .unwrap();
        let code = loop {
            match tokio::time::timeout(Duration::from_secs(10), pia.next()).await {
                Ok(Some(Event::Frame(Frame::Invite { code }))) => break code,
                Ok(Some(_)) => {}
                other => panic!("no invite: {other:?}"),
            }
        };
        let (cmds, mut updates) = thread(&dir.join("me"));
        cmds.send(Cmd::Connect {
            address: key.clone(),
            invite: Some(code),
            claim: None,
            who: None,
        })
        .unwrap();
        online(&mut updates, Duration::from_secs(20)).await;
        cmds.send(Cmd::JoinVoice {
            server: key.clone(),
            channel: voice.clone(),
        })
        .unwrap();
        assert!(connected(&mut updates, &key).await, "no call");
        // What the window is told is not looked at further.
        let drain = tokio::spawn(async move { while updates.recv().await.is_some() {} });
        cmds.send(Cmd::ShareOptions(ShareOptions {
            max: (640, 640),
            fps: 15,
            ..ShareOptions::default()
        }))
        .unwrap();
        cmds.send(Cmd::Share(true)).unwrap();

        let mut call = Call::join_with_video(&pia.handle(), &voice, &[VideoCodec::Vp8])
            .await
            .unwrap();
        let mut decoder = schatter_video::Vp8Decoder::new();
        let (mut watching, mut pictures, mut other) = (false, 0u32, 0u32);
        let mut size = (0, 0);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        while pictures < 20 {
            tokio::select! {
                _ = tokio::time::sleep_until(deadline) => panic!(
                    "{pictures} pictures in VP8, {other} frames in another codec; watching: {watching}"
                ),
                event = pia.next() => match event {
                    Some(Event::Frame(frame)) => {
                        if call.signal(&frame) {
                            continue;
                        }
                        if let Frame::VoiceState { state } = &frame
                            && state.screen
                            && state.user != pia_id.id()
                            && !watching
                        {
                            watching = true;
                            call.watch(&state.user, true).await.unwrap();
                        }
                    }
                    Some(_) => {}
                    None => panic!("Pia's session ended"),
                },
                event = call.next() => match event {
                    Some(VoiceEvent::Video { codec: VideoCodec::Vp8, data, .. }) => {
                        if let Ok(Some(picture)) = decoder.decode(&data) {
                            size = (picture.width, picture.height);
                            pictures += 1;
                        }
                    }
                    Some(VoiceEvent::Video { .. }) => other += 1,
                    Some(VoiceEvent::Closed(why)) => panic!("Pia's call ended: {why}"),
                    Some(_) => {}
                    None => panic!("Pia's call ended"),
                },
            }
        }
        assert_eq!(other, 0, "frames this viewer cannot show were sent");
        assert!(size.0 > 0 && size.0 <= 640 && size.1 <= 640, "{size:?}");
        cmds.send(Cmd::Share(false)).unwrap();
        drop(cmds);
        drain.abort();
        call.leave().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A share under Wayland, through the desktop's portal and its
    /// compositor, as `wayland-share.sh` sets them up: the whole of the
    /// worker's share, from the portal to the pictures sent into a call.
    /// What the compositor does meanwhile (its screen's size, the screen
    /// going away) is done with `swaymsg`.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs a Wayland compositor and its portal: wayland-share.sh runs it"]
    async fn a_share_under_wayland_follows_the_screen_and_ends_with_it() {
        use schatter_core::wire::ChannelKind;
        let sway = |args: &[&str]| {
            let out = std::process::Command::new("swaymsg").args(args).output();
            assert!(out.is_ok_and(|o| o.status.success()), "swaymsg {args:?}");
        };
        let dir = scratch("share-wayland");
        let (a, claim) = server(&dir.join("a")).await;
        let (cmds, mut updates) = thread(&dir.join("me"));
        let key = format!("http://{a}");
        cmds.send(Cmd::Connect {
            address: key.clone(),
            invite: None,
            claim,
            who: None,
        })
        .unwrap();
        let ready = online(&mut updates, Duration::from_secs(20)).await;
        let voice = ready
            .channels
            .iter()
            .find(|c| c.kind == ChannelKind::Voice)
            .unwrap()
            .id
            .clone();
        cmds.send(Cmd::JoinVoice {
            server: key.clone(),
            channel: voice,
        })
        .unwrap();
        assert!(connected(&mut updates, &key).await, "no call");
        // Pictures of the width (and height) the screen has, within 30 s.
        async fn shared(
            updates: &mut mpsc::Receiver<Update>,
            size: (u32, u32),
        ) -> Result<ShareStats, String> {
            let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
            loop {
                match tokio::time::timeout_at(deadline, updates.recv()).await {
                    Ok(Some(Update::Share(Some(stats))))
                        if (stats.width, stats.height) == size && stats.mbit > 0.0 =>
                    {
                        return Ok(stats);
                    }
                    Ok(Some(Update::Notice(why))) => return Err(why),
                    Ok(Some(_)) => {}
                    _ => return Err("nothing came".into()),
                }
            }
        }
        // The screen as the script made it, and what it is nudged to
        // (what changes on it is what makes the compositor send a frame).
        let (w, h) = (1280, 800);
        let store = Store::at(&dir.join("me")).unwrap();
        assert_eq!(store.portal_token(), None);
        let before = SHARES.load(Ordering::SeqCst);
        cmds.send(Cmd::ShareOptions(ShareOptions {
            target: "portal".into(),
            fps: 15,
            max: (1920, 1080),
            ..ShareOptions::default()
        }))
        .unwrap();
        cmds.send(Cmd::Share(true)).unwrap();
        let nudge = std::thread::spawn(|| {
            for c in ["112233", "445566", "778899", "aabbcc"]
                .iter()
                .cycle()
                .take(40)
            {
                std::thread::sleep(Duration::from_millis(500));
                let _ = std::process::Command::new("swaymsg")
                    .args([
                        "output",
                        "HEADLESS-1",
                        "bg",
                        &format!("#{c}"),
                        "solid_color",
                    ])
                    .output();
            }
        });
        let first = shared(&mut updates, (w, h)).await.expect("no share");
        println!("shared {}x{}", first.width, first.height);
        assert_eq!(SHARES.load(Ordering::SeqCst), before + 1);
        // The desktop's token is kept, for the next share to be asked with.
        assert!(store.portal_token().is_some(), "no token was kept");
        // The screen changes its size: the same share sends pictures of it.
        // Not where the script found a backend that may die over it
        // (xdg-desktop-portal-wlr 0.8.1, wayland-share.sh step 4).
        let (w, h) = if std::env::var("SCHATTER_WAYLAND_RESIZE").as_deref() == Ok("0") {
            println!("the change of size is left out: the backend may die over it");
            (w, h)
        } else {
            sway(&["output", "HEADLESS-1", "mode", "1024x768"]);
            shared(&mut updates, (1024, 768))
                .await
                .expect("the new size was not followed");
            (1024, 768)
        };
        assert_eq!(SHARES.load(Ordering::SeqCst), before + 1);
        // Without the pointer: looked at afresh, with the token, which the
        // desktop took without asking.
        cmds.send(Cmd::ShareOptions(ShareOptions {
            target: "portal".into(),
            fps: 15,
            max: (1920, 1080),
            pointer: false,
            ..ShareOptions::default()
        }))
        .unwrap();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        while SHARES.load(Ordering::SeqCst) == before + 1 {
            assert!(
                tokio::time::Instant::now() < deadline,
                "not looked at afresh"
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        shared(&mut updates, (w, h))
            .await
            .expect("no share after it");
        // Stopped while it is being asked for the screen: nothing is left.
        cmds.send(Cmd::Share(false)).unwrap();
        tokio::time::sleep(Duration::from_secs(2)).await;
        while updates.try_recv().is_ok() {}
        cmds.send(Cmd::Share(true)).unwrap();
        shared(&mut updates, (w, h)).await.expect("again");
        // The compositor takes the screen away: the share ends, said in
        // words, and the next one is the person's to start.
        sway(&["output", "HEADLESS-1", "disable"]);
        let why = shared(&mut updates, (0, 0)).await.expect_err("it went on");
        println!("ended: {why}");
        assert_eq!(why, crate::ui::i18n::t("voice.share.failed"));
        nudge.join().unwrap();
    }

    /// What a call and a table ask of a server that stops reading holds
    /// up only that server: what goes to another one still comes through
    /// at once, and a call is joined there.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_server_that_stops_reading_holds_up_no_call_table_or_other_server() {
        use schatter_core::wire::ChannelKind;
        let dir = scratch("deaf-call");
        let (a, a_claim) = server(&dir.join("a")).await;
        let (b, b_claim) = server(&dir.join("b")).await;
        let deaf = Arc::new(AtomicBool::new(false));
        let b = proxy(b, None, deaf.clone(), Arc::default());
        let (cmds, mut updates) = thread(&dir.join("me"));
        let channel_of = |ready: &Ready, kind: ChannelKind| {
            ready
                .channels
                .iter()
                .find(|c| c.kind == kind)
                .unwrap()
                .id
                .clone()
        };
        let (a_key, b_key) = (format!("http://{a}"), format!("http://{b}"));
        cmds.send(Cmd::Connect {
            address: a_key.clone(),
            invite: None,
            claim: a_claim,
            who: None,
        })
        .unwrap();
        let ready = online(&mut updates, Duration::from_secs(20)).await;
        let (a_text, a_voice) = (
            channel_of(&ready, ChannelKind::Text),
            channel_of(&ready, ChannelKind::Voice),
        );
        cmds.send(Cmd::Connect {
            address: b_key.clone(),
            invite: None,
            claim: b_claim,
            who: None,
        })
        .unwrap();
        let ready = online(&mut updates, Duration::from_secs(20)).await;
        let (b_text, b_voice) = (
            channel_of(&ready, ChannelKind::Text),
            channel_of(&ready, ChannelKind::Voice),
        );
        // In a call on B.
        cmds.send(Cmd::JoinVoice {
            server: b_key.clone(),
            channel: b_voice,
        })
        .unwrap();
        assert!(connected(&mut updates, &b_key).await, "no call on B");
        // B stops reading. What is sent to it fills the connection's
        // buffers, then its queue, then the sends that wait for room: B is
        // full once it refuses messages sent after a pause, which were sent
        // while fewer than half of the waiting ones could have gone.
        deaf.store(true, Ordering::SeqCst);
        let text = "x".repeat(32 * 1024);
        let mut full = false;
        for _ in 0..100 {
            for _ in 0..OUTBOX / 2 {
                cmds.send(Cmd::Say {
                    server: b_key.clone(),
                    channel: b_text.clone(),
                    id: schatter_core::new_id().unwrap(),
                    text: text.clone(),
                    meta: None,
                })
                .unwrap();
            }
            let pause = tokio::time::Instant::now() + Duration::from_millis(200);
            while let Ok(Some(update)) = tokio::time::timeout_at(pause, updates.recv()).await {
                full |= matches!(update, Update::NotSent { server, .. } if server == b_key);
            }
            if full {
                break;
            }
        }
        assert!(
            full,
            "server B never stopped taking: the test tests nothing"
        );
        // Everything the call and a table ask of B: each of these was
        // waited for on the thread every server shares.
        for cmd in [
            Cmd::SetMuted(true),
            Cmd::Watch {
                user: "someone".into(),
                on: true,
            },
            Cmd::Share(true),
            Cmd::Share(false),
            Cmd::JoinTable {
                server: b_key.clone(),
                table: schatter_core::new_id().unwrap(),
                channel: b_text.clone(),
                game: "pool",
                seats: 2,
            },
            Cmd::LeaveTable,
            Cmd::Ephemeral {
                server: b_key.clone(),
                channel: b_text.clone(),
                id: schatter_core::new_id().unwrap(),
                text: "soon gone".into(),
                files: Vec::new(),
                strip_location: true,
                ttl: ephemeral::MIN_TTL,
            },
            Cmd::LeaveVoice,
            Cmd::JoinVoice {
                server: a_key.clone(),
                channel: a_voice,
            },
        ] {
            cmds.send(cmd).unwrap();
        }
        let id = schatter_core::new_id().unwrap();
        cmds.send(Cmd::Say {
            server: a_key.clone(),
            channel: a_text,
            id: id.clone(),
            text: "still here".into(),
            meta: None,
        })
        .unwrap();
        let asked = Instant::now();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        let (mut came, mut joined) = (false, false);
        while !(came && joined) {
            match tokio::time::timeout_at(deadline, updates.recv()).await {
                Ok(Some(Update::Frame { server, frame })) if server == a_key => {
                    came |= matches!(&*frame, Frame::Message { m } if m.id == id);
                }
                Ok(Some(Update::Voice(status))) => {
                    joined |= status.connected && status.server.as_deref() == Some(&a_key);
                }
                Ok(Some(_)) => {}
                _ => break,
            }
        }
        eprintln!(
            "server A's message came: {came}, a call on A: {joined}, after {:?}",
            asked.elapsed()
        );
        deaf.store(false, Ordering::SeqCst);
        drop(cmds);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(came, "server A's message did not come within 10 s");
        assert!(joined, "no call on server A within 10 s");
    }

    /// Sends to one server go in the order they were made, even when one
    /// takes a while (as leaving a call does) and the next would not.
    #[tokio::test(flavor = "multi_thread")]
    async fn sends_to_a_server_keep_their_order() {
        let dir = scratch("order");
        let (addr, claim) = server(&dir.join("server")).await;
        let (tx, _rx) = mpsc::channel(UPDATES);
        let mut worker = worker_alone(&dir.join("me"), tx);
        let key = format!("http://{addr}");
        let mut options = Options::new(&key);
        options.claim = claim;
        let (session, _) = Session::connect(&worker.first.identity, &options)
            .await
            .unwrap();
        let mut conn = Conn::new(None, None, None);
        conn.handle = Some(session.handle());
        worker.conns.insert(key.clone(), conn);
        let order = Arc::new(std::sync::Mutex::new(Vec::new()));
        for (n, wait) in [(1, 300), (2, 0), (3, 100), (4, 0)] {
            let order = order.clone();
            assert!(worker.send_to(&key, |_| async move {
                tokio::time::sleep(Duration::from_millis(wait)).await;
                order.lock().unwrap().push(n);
            }));
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        let outbox = worker.conns[&key].outbox.clone();
        while (order.lock().unwrap().len() < 4 || outbox.load(Ordering::SeqCst) > 0)
            && Instant::now() < deadline
        {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(*order.lock().unwrap(), [1, 2, 3, 4]);
        assert_eq!(outbox.load(Ordering::SeqCst), 0);
        drop(session);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ------------------------------------------------------------- R12-6

    /// Downloads run two at a time, and no more is read than the size the
    /// message names.
    #[tokio::test(flavor = "multi_thread")]
    async fn r12_6_downloads_run_two_at_a_time_and_stop_at_their_size() {
        let dir = scratch("downloads");
        let (real, claim) = server(&dir.join("server")).await;
        // Files are answered with this many bytes, slowly, and counted.
        let at_once = Arc::new(AtomicUsize::new(0));
        let most = Arc::new(AtomicUsize::new(0));
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let proxy_addr = listener.local_addr().unwrap();
        {
            let (at_once, most) = (at_once.clone(), most.clone());
            std::thread::spawn(move || {
                for client in listener.incoming().map_while(Result::ok) {
                    let (at_once, most) = (at_once.clone(), most.clone());
                    std::thread::spawn(move || {
                        let mut client = client;
                        let mut first = vec![0u8; 8192];
                        let Ok(n) = client.read(&mut first) else {
                            return;
                        };
                        if first[..n].starts_with(b"GET /f/") {
                            // Counted from the request until the answer's
                            // head: a while, during which the download
                            // holds its turn.
                            let now = at_once.fetch_add(1, Ordering::SeqCst) + 1;
                            most.fetch_max(now, Ordering::SeqCst);
                            std::thread::sleep(Duration::from_millis(300));
                            at_once.fetch_sub(1, Ordering::SeqCst);
                            let size = 4 << 20;
                            let head = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n"
                            );
                            let _ = client.write_all(head.as_bytes());
                            let zeros = vec![0u8; size];
                            let _ = client.write_all(&zeros);
                            return;
                        }
                        let Ok(mut up) = TcpStream::connect(real) else {
                            return;
                        };
                        let _ = up.write_all(&first[..n]);
                        let (mut c2, mut u2) =
                            (client.try_clone().unwrap(), up.try_clone().unwrap());
                        std::thread::spawn(move || {
                            let _ = std::io::copy(&mut u2, &mut c2);
                            let _ = c2.shutdown(std::net::Shutdown::Both);
                        });
                        let _ = std::io::copy(&mut client, &mut up);
                    });
                }
            });
        }
        let (cmds, mut updates) = thread(&dir.join("me"));
        cmds.send(Cmd::Connect {
            address: format!("http://{proxy_addr}"),
            invite: None,
            claim,
            who: None,
        })
        .unwrap();
        let key = loop {
            match tokio::time::timeout(Duration::from_secs(20), updates.recv()).await {
                Ok(Some(Update::Online { server, .. })) => break server,
                Ok(Some(_)) => {}
                _ => panic!("never online"),
            }
        };
        for n in 0..4 {
            cmds.send(Cmd::Download {
                server: key.clone(),
                hash: format!("{n:064x}"),
                name: format!("f{n}.bin"),
                // Signed as 1 MiB: the 4 MiB the server sends is too long.
                size: 1 << 20,
                to: dir.join(format!("f{n}.bin")),
            })
            .unwrap();
        }
        let mut errors = Vec::new();
        while errors.len() < 4 {
            match tokio::time::timeout(Duration::from_secs(60), updates.recv()).await {
                Ok(Some(Update::Saved { error, .. })) => errors.push(error),
                Ok(Some(_)) => {}
                _ => panic!("downloads never ended: {errors:?}"),
            }
        }
        let most = most.load(Ordering::SeqCst);
        let left = (0..4).any(|n| dir.join(format!("f{n}.bin")).exists());
        drop(cmds);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(errors.iter().all(Option::is_some), "{errors:?}");
        assert!(
            errors
                .iter()
                .flatten()
                .all(|e| !e.contains("is not the one")),
            "the whole body was read before it was refused: {errors:?}"
        );
        assert!(most <= DOWNLOADS_AT_ONCE, "{most} downloads at once");
        assert!(!left, "nothing is left where the file would go");
    }
}

/// Verification of review finding R12-6 (`docs/review/12-native-net.md`,
/// `docs/review/verify-08-native-memory.md`): a download was read whole
/// into memory, up to the server's own upload limit (at most 2 GiB), with
/// nothing limiting how many run at once. Fixed by fix-08: it now runs.
#[cfg(test)]
mod verify_08 {
    use super::*;
    use clap::Parser;
    use schatter_server::config::Config;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};

    fn rss_mb() -> u64 {
        std::fs::read_to_string("/proc/self/status")
            .unwrap_or_default()
            .lines()
            .find_map(|l| l.strip_prefix("VmRSS:"))
            .and_then(|v| v.trim().trim_end_matches("kB").trim().parse::<u64>().ok())
            .unwrap_or(0)
            / 1024
    }

    /// In front of the server: what is not a file goes through; a file is
    /// answered with `size` bytes of nothing, which no hash matches.
    fn junk_files(server: std::net::SocketAddr, size: usize) -> std::net::SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for client in listener.incoming().map_while(Result::ok) {
                std::thread::spawn(move || {
                    let mut client = client;
                    let mut first = vec![0u8; 8192];
                    let Ok(n) = client.read(&mut first) else {
                        return;
                    };
                    if first[..n].starts_with(b"GET /f/") {
                        let head = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n"
                        );
                        let _ = client.write_all(head.as_bytes());
                        let zeros = vec![0u8; 1 << 20];
                        let mut left = size;
                        while left > 0 {
                            let n = left.min(zeros.len());
                            if client.write_all(&zeros[..n]).is_err() {
                                return;
                            }
                            left -= n;
                        }
                        return;
                    }
                    let Ok(mut up) = TcpStream::connect(server) else {
                        return;
                    };
                    if up.write_all(&first[..n]).is_err() {
                        return;
                    }
                    let (mut c2, mut u2) = (client.try_clone().unwrap(), up.try_clone().unwrap());
                    std::thread::spawn(move || {
                        let _ = std::io::copy(&mut u2, &mut c2);
                        let _ = c2.shutdown(std::net::Shutdown::Both);
                    });
                    let _ = std::io::copy(&mut client, &mut up);
                    let _ = up.shutdown(std::net::Shutdown::Both);
                });
            }
        });
        addr
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn r12_6_downloads_are_held_whole_and_run_without_a_limit() {
        const AT_ONCE: usize = 3;
        let dir = std::env::temp_dir().join(format!("schatter-verify-dl-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // A server that takes uploads of up to 2147 MB.
        let args = [
            "schatter".to_owned(),
            "--listen=127.0.0.1:0".to_owned(),
            "--voice-port=0".to_owned(),
            "--voice-ip=127.0.0.1".to_owned(),
            "--max-upload-mb=2147".to_owned(),
            format!("--data-dir={}", dir.join("server").display()),
            "--guest-mode=off".to_owned(),
        ];
        let server = schatter_server::Server::bind(Config::parse_from(args))
            .await
            .unwrap();
        let (real, claim) = (server.addr, server.claim_token.clone());
        tokio::spawn(async move {
            let _ = server.serve(std::future::pending::<()>()).await;
        });
        // fix-08: 768 MiB rather than 2 GiB, so that the test stays within
        // a small machine while it fails (three held whole: 2.3 GB).
        let proxy = junk_files(real, 768 << 20);
        let store = Arc::new(Store::at(&dir.join("me")).unwrap());
        let identity = store.identity("Mo").unwrap();
        // SAFETY: tests of this module set it to the same value.
        unsafe { std::env::set_var("SCHATTER_AUDIO", "null") };
        let (cmds, mut updates) = started(
            identity,
            store,
            Stage::default(),
            crate::film::Players::default(),
            Settings::default(),
            false,
        );
        cmds.send(Cmd::Connect {
            address: format!("http://{proxy}"),
            invite: None,
            claim,
            who: None,
        })
        .unwrap();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
        let key = loop {
            match tokio::time::timeout_at(deadline, updates.recv()).await {
                Ok(Some(Update::Online { server, ready })) => {
                    assert_eq!(ready.server.limits.upload, 2_147_000_000);
                    break server;
                }
                Ok(Some(_)) => {}
                _ => panic!("never online"),
            }
        };
        let before = rss_mb();
        for n in 0..AT_ONCE {
            cmds.send(Cmd::Download {
                server: key.clone(),
                hash: format!("{n:064x}"),
                name: format!("big{n}.bin"),
                // fix-08: the size the message signed.
                size: 1 << 20,
                to: dir.join(format!("big{n}.bin")),
            })
            .unwrap();
        }
        let started = std::time::Instant::now();
        let mut peak = before;
        let mut saved = 0;
        while saved < AT_ONCE && started.elapsed() < Duration::from_secs(300) {
            peak = peak.max(rss_mb());
            if let Ok(Some(Update::Saved { error, .. })) =
                tokio::time::timeout(Duration::from_millis(50), updates.recv()).await
            {
                println!("saved: {error:?}");
                saved += 1;
            }
        }
        let held = peak - before;
        println!(
            "RESULT downloads={AT_ONCE} rss_before={before} MB rss_peak={peak} MB held={held} MB in {:?}",
            started.elapsed()
        );
        let _ = std::fs::remove_dir_all(&dir);
        // Two at a time, cut at the signed size: a few MB at most.
        assert!(held < 256, "{held} MB held for {AT_ONCE} downloads");
    }
}

/// What happens to a connection that cannot be made, is lost or is ended by
/// a moderator, as the web client has it (`server.svelte.ts`): the tries,
/// the number of them, and what is said.
#[cfg(test)]
mod connection_tests {
    use super::*;

    fn worker(name: &str) -> (Worker, mpsc::Receiver<Update>, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("schatter-conn-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = Arc::new(Store::at(&dir).unwrap());
        let identity = store.identity("Mo").unwrap();
        let (updates_tx, updates) = mpsc::channel(UPDATES);
        let worker = Worker::new(
            identity,
            store,
            Stage::default(),
            crate::film::Players::default(),
            Settings::default(),
            false,
            updates_tx,
        );
        (worker, updates, dir)
    }

    const SERVER: &str = "http://127.0.0.1:9";

    fn with_server(w: &mut Worker) {
        let mut conn = Conn::new(None, None, None);
        conn.connecting = true;
        conn.name = "Lounge".into();
        w.conns.insert(SERVER.into(), conn);
    }

    /// The statuses told so far, in order.
    fn statuses(updates: &mut mpsc::Receiver<Update>) -> Vec<ConnStatus> {
        let mut told = Vec::new();
        while let Ok(update) = updates.try_recv() {
            if let Update::Status { status, .. } = update {
                told.push(status);
            }
        }
        told
    }

    fn voice_notes(updates: &mut mpsc::Receiver<Update>) -> Vec<(String, bool)> {
        let mut told = Vec::new();
        while let Ok(update) = updates.try_recv() {
            if let Update::VoiceError { text, failed } = update {
                told.push((text, failed));
            }
        }
        told
    }

    fn network() -> Error {
        Error::Network("no route".into())
    }

    /// Where no more conversations can be known, a press on "Message" says
    /// so, in the window's words. That the core refuses then is its test
    /// (`past_the_last_conversation_none_is_asked_for`).
    #[test]
    fn a_conversation_too_many_is_said() {
        let said = not_asked(&Error::ManyTalks).unwrap();
        assert!(said != "sidebar.dm.full" && !said.is_empty(), "{said}");
        assert_eq!(not_asked(&Error::Closed), None);
    }

    #[tokio::test]
    async fn a_server_that_stays_away_is_tried_eight_times_and_then_given_up() {
        let (mut w, mut updates, dir) = worker("eight");
        with_server(&mut w);
        for _ in 0..crate::retry::LIMIT {
            w.refused(SERVER.into(), network());
        }
        let told = statuses(&mut updates);
        // After each failed attempt: waiting, and the number of the next,
        // of eight; after the eighth, nothing more is tried.
        let mut expected: Vec<ConnStatus> = (2..=crate::retry::LIMIT)
            .map(|tries| ConnStatus::Offline { tries })
            .collect();
        expected.push(ConnStatus::Unreachable);
        assert_eq!(told, expected);
        let conn = &w.conns[SERVER];
        // From then on every few minutes, one attempt each time.
        let wait = conn.retry_at.unwrap() - tokio::time::Instant::now();
        assert!(
            wait > Duration::from_secs(220) || retry_scale() < 1.0,
            "{wait:?}"
        );
        w.connect(SERVER);
        w.conns.get_mut(SERVER).unwrap().connecting = false;
        w.refused(SERVER.into(), network());
        assert_eq!(
            statuses(&mut updates),
            [ConnStatus::Connecting, ConnStatus::Unreachable]
        );
        assert!(w.conns[SERVER].retry_at.is_some(), "and once more after it");
        // Asking again starts the count over.
        w.command(Cmd::Retry {
            server: SERVER.into(),
            trust: false,
            invite: None,
        })
        .await;
        assert_eq!(w.conns[SERVER].failures, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_server_given_up_on_is_tried_again_when_the_network_comes_back() {
        let (mut w, mut updates, dir) = worker("online");
        with_server(&mut w);
        for _ in 0..crate::retry::LIMIT {
            w.refused(SERVER.into(), network());
        }
        let _ = statuses(&mut updates);
        assert!(w.conns[SERVER].unreachable);
        assert_eq!(w.conns[SERVER].failures, crate::retry::LIMIT);
        w.network_back();
        // The count is over, and it is trying.
        assert_eq!(w.conns[SERVER].failures, 0);
        assert!(!w.conns[SERVER].unreachable);
        assert!(w.conns[SERVER].connecting);
        let told = statuses(&mut updates);
        assert!(
            matches!(
                told.last(),
                Some(ConnStatus::Connecting | ConnStatus::Reconnecting)
            ),
            "{told:?}"
        );
        // Nothing is given up on now: the network coming back again asks
        // for nothing more.
        w.network_back();
        assert!(statuses(&mut updates).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_server_given_up_on_is_tried_once_when_the_window_is_looked_at() {
        let (mut w, mut updates, dir) = worker("looked-at");
        with_server(&mut w);
        // Waiting for a quick attempt, it has nothing to hurry for.
        w.refused(SERVER.into(), network());
        let at = w.conns[SERVER].retry_at;
        w.look_again();
        assert_eq!(w.conns[SERVER].retry_at, at);
        for _ in 1..crate::retry::LIMIT {
            w.refused(SERVER.into(), network());
        }
        let _ = statuses(&mut updates);
        // The last attempt was only just made: a window clicked back and
        // forth asks for nothing.
        w.conns.get_mut(SERVER).unwrap().connecting = false;
        w.conns.get_mut(SERVER).unwrap().tried_at = Some(tokio::time::Instant::now());
        w.look_again();
        assert!(statuses(&mut updates).is_empty());
        w.conns.get_mut(SERVER).unwrap().tried_at =
            tokio::time::Instant::now().checked_sub(Duration::from_secs(31));
        w.look_again();
        w.look_again();
        assert_eq!(statuses(&mut updates), [ConnStatus::Connecting]);
        // One attempt, not eight more.
        assert_eq!(w.conns[SERVER].failures, crate::retry::LIMIT);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_server_that_refused_is_not_tried_when_the_network_comes_back() {
        let (mut w, mut updates, dir) = worker("online-refused");
        with_server(&mut w);
        // Waiting between tries is not given up on either.
        w.refused(SERVER.into(), network());
        let _ = statuses(&mut updates);
        assert!(!w.conns[SERVER].unreachable);
        let at = w.conns[SERVER].retry_at;
        w.network_back();
        assert_eq!(w.conns[SERVER].retry_at, at);
        assert!(statuses(&mut updates).is_empty());
        // One a moderator removed from: its own word, no network's.
        w.conns.get_mut(SERVER).unwrap().connecting = false;
        w.event(
            SERVER.into(),
            Event::Frame(Frame::Error {
                code: "banned".into(),
                message: "Be nice next time.".into(),
                reference: None,
                call: None,
            }),
        )
        .await;
        w.lost(SERVER.into(), Closed::Remote("closed".into())).await;
        let _ = statuses(&mut updates);
        w.network_back();
        w.look_again();
        assert!(statuses(&mut updates).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn the_waits_between_tries_are_the_web_clients() {
        let (mut w, _updates, dir) = worker("waits");
        with_server(&mut w);
        let mut waits = Vec::new();
        for _ in 1..crate::retry::LIMIT {
            let before = tokio::time::Instant::now();
            w.refused(SERVER.into(), network());
            waits.push(w.conns[SERVER].retry_at.unwrap() - before);
        }
        // 1, 2, 4, 8, 16, 30, 30 seconds, a quarter more or less.
        for (wait, base) in waits.iter().zip([1.0, 2.0, 4.0, 8.0, 16.0, 30.0, 30.0]) {
            let s = wait.as_secs_f64();
            assert!(
                (base * 0.74..=base * 1.26).contains(&s) || retry_scale() < 1.0,
                "{s} for {base}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_connection_that_lasted_starts_the_count_over_and_one_that_did_not_does_not() {
        let (mut w, mut updates, dir) = worker("stayed");
        with_server(&mut w);
        w.conns.get_mut(SERVER).unwrap().failures = 5;
        // Up for a short while only: the next wait is the sixth.
        w.conns.get_mut(SERVER).unwrap().up_at = Some(tokio::time::Instant::now());
        w.lost(SERVER.into(), Closed::Remote("gone".into())).await;
        assert_eq!(
            statuses(&mut updates).last(),
            Some(&ConnStatus::Offline { tries: 7 })
        );
        // Up for long: it was a server that worked.
        w.conns.get_mut(SERVER).unwrap().up_at =
            tokio::time::Instant::now().checked_sub(Duration::from_secs(120));
        w.lost(SERVER.into(), Closed::Remote("gone".into())).await;
        assert_eq!(
            statuses(&mut updates).last(),
            Some(&ConnStatus::Offline { tries: 2 })
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn someone_kicked_or_banned_is_not_connected_by_itself_and_is_told_why() {
        for code in ["kicked", "banned"] {
            let (mut w, mut updates, dir) = worker(code);
            with_server(&mut w);
            w.conns.get_mut(SERVER).unwrap().connecting = false;
            w.event(
                SERVER.into(),
                Event::Frame(Frame::Error {
                    code: code.into(),
                    message: "Be nice next time.".into(),
                    reference: None,
                    call: None,
                }),
            )
            .await;
            w.lost(SERVER.into(), Closed::Remote("closed".into())).await;
            let told = statuses(&mut updates);
            assert_eq!(
                told.last(),
                Some(&ConnStatus::Failed {
                    why: "Be nice next time.".into(),
                    changed: false
                }),
                "{code}"
            );
            let conn = &w.conns[SERVER];
            assert!(conn.retry_at.is_none(), "{code}: no try is waited for");
            assert_eq!(conn.failures, 0);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[tokio::test]
    async fn a_kick_with_no_words_says_something() {
        let (mut w, mut updates, dir) = worker("kick-quiet");
        with_server(&mut w);
        w.event(
            SERVER.into(),
            Event::Frame(Frame::Error {
                code: "kicked".into(),
                message: "  ".into(),
                reference: None,
                call: None,
            }),
        )
        .await;
        w.lost(SERVER.into(), Closed::Remote("closed".into())).await;
        let Some(ConnStatus::Failed { why, .. }) = statuses(&mut updates).pop() else {
            panic!("not failed")
        };
        assert_eq!(why, crate::ui::i18n::t("core.conn.rejectedLogin"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_connection_that_gives_up_ends_the_call_in_it_and_says_so() {
        for kicked in [false, true] {
            let (mut w, mut updates, dir) = worker("voice-ended");
            with_server(&mut w);
            w.want_voice = Some((SERVER.into(), "lounge".into()));
            if kicked {
                w.event(
                    SERVER.into(),
                    Event::Frame(Frame::Error {
                        code: "banned".into(),
                        message: "Gone.".into(),
                        reference: None,
                        call: None,
                    }),
                )
                .await;
                w.lost(SERVER.into(), Closed::Remote("closed".into())).await;
            } else {
                // Tried again while it waits: the call is waited for.
                w.refused(SERVER.into(), network());
                assert!(w.want_voice.is_some());
                for _ in 1..crate::retry::LIMIT {
                    w.refused(SERVER.into(), network());
                }
            }
            assert!(w.want_voice.is_none(), "no call is wanted any more");
            let notes = voice_notes(&mut updates);
            assert_eq!(
                notes,
                vec![(
                    crate::ui::i18n::tp("voice.closed.gaveUp", &[("server", "Lounge")]),
                    false
                )],
                "kicked: {kicked}"
            );
            assert!(notes[0].0.contains("Lounge"));
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[tokio::test]
    async fn what_goes_wrong_when_connecting_is_said_in_the_web_clients_words() {
        use crate::ui::i18n::{t, tp};
        let failed = |why: String, changed| ConnStatus::Failed { why, changed };
        let cases: Vec<(Error, ConnStatus)> = vec![
            (
                Error::ServerProof,
                failed(t("core.conn.serverProof"), false),
            ),
            (
                Error::Version(9),
                failed(
                    tp(
                        "core.conn.protocolVersion",
                        &[
                            ("server", "9"),
                            ("client", &schatter_proto::PROTOCOL_VERSION.to_string()),
                        ],
                    ),
                    false,
                ),
            ),
            (
                Error::Address("no".into()),
                failed(t("core.conn.badAddress"), false),
            ),
            (
                Error::ServerChanged {
                    expected: "a".into(),
                    found: "b".into(),
                },
                failed(t("core.conn.identityChanged"), true),
            ),
            (
                Error::Protocol("the server changed its id".into()),
                failed(t("core.conn.identityMismatch"), false),
            ),
            (
                Error::Protocol("logged in as someone else".into()),
                failed(t("core.conn.identityMismatch"), false),
            ),
            (
                Error::Refused {
                    code: "banned".into(),
                    message: "You cannot join this server.".into(),
                },
                failed("You cannot join this server.".into(), false),
            ),
            (
                Error::Refused {
                    code: "nope".into(),
                    message: String::new(),
                },
                failed(t("core.conn.rejectedLogin"), false),
            ),
        ];
        for (error, status) in cases {
            let (mut w, mut updates, dir) = worker("words");
            with_server(&mut w);
            let shown = format!("{error:?}");
            w.refused(SERVER.into(), error);
            assert_eq!(statuses(&mut updates), vec![status], "{shown}");
            assert!(w.conns[SERVER].retry_at.is_none(), "{shown}");
            let _ = std::fs::remove_dir_all(&dir);
        }
        // A server that says nothing sensible is waited for, as on the web
        // (where the frames that cannot be read are dropped and the attempt
        // times out), and so is one that is too busy.
        for error in [
            Error::Protocol("no challenge".into()),
            Error::Refused {
                code: "rate_limited".into(),
                message: "Slow down.".into(),
            },
            Error::Timeout("connecting"),
            Error::Closed,
        ] {
            let (mut w, mut updates, dir) = worker("waited");
            with_server(&mut w);
            let shown = format!("{error:?}");
            w.refused(SERVER.into(), error);
            assert_eq!(
                statuses(&mut updates),
                vec![ConnStatus::Offline { tries: 2 }],
                "{shown}"
            );
            assert!(w.conns[SERVER].retry_at.is_some(), "{shown}");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[tokio::test]
    async fn an_invite_that_was_given_and_refused_is_called_invalid() {
        let required = || Error::Refused {
            code: "invite_required".into(),
            message: "This server is invite-only.".into(),
        };
        // None was given: it is asked for.
        let (mut w, mut updates, dir) = worker("invite-none");
        with_server(&mut w);
        w.refused(SERVER.into(), required());
        assert_eq!(
            statuses(&mut updates),
            vec![ConnStatus::NeedsInvite { invalid: false }]
        );
        // One was given and the server did not take it.
        w.conns.get_mut(SERVER).unwrap().invite = Some("STALE".into());
        w.refused(SERVER.into(), required());
        assert_eq!(
            statuses(&mut updates),
            vec![ConnStatus::NeedsInvite { invalid: true }]
        );
        // And it is not given again: the next refusal is the plain one.
        assert!(w.conns[SERVER].invite.is_none());
        w.refused(SERVER.into(), required());
        assert_eq!(
            statuses(&mut updates),
            vec![ConnStatus::NeedsInvite { invalid: false }]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn taking_a_server_off_the_list_forgets_how_far_it_was_read() {
        let (mut w, _updates, dir) = worker("forget");
        with_server(&mut w);
        let id = "ab".repeat(32);
        w.conns.get_mut(SERVER).unwrap().pin = Some(id.clone());
        let marks = BTreeMap::from([("general".to_owned(), 7)]);
        w.store.save_read_marks(&id, &marks).unwrap();
        assert_eq!(w.store.read_marks(&id), marks);
        w.command(Cmd::Remove {
            server: SERVER.into(),
        })
        .await;
        assert!(w.store.read_marks(&id).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
