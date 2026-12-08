//! The game host: runs a game module (WebAssembly) in a box, on a thread
//! of its own, and wires it to a table (`docs/design/games-proposal.md`).
//!
//! No GPUI here, so that tests run a module without a window.
//!
//! - `runtime`: the module in wasmi, with fuel, a memory limit and the
//!   imports of the game interface, nothing else.
//! - `shapes`: what a game draws, read as hostile.
//! - `sound`: the sounds a game may ask for, and how they are made.
//! - `seal`: signing what a game sends, checking what arrives.
//! - `table`: the game thread, the [`Link`] a table is reached through,
//!   and the two links there are today, a loopback and hot-seat.
//!
//! The interface a game module has (version 1):
//!
//! | export | |
//! |---|---|
//! | `memory` | its one memory, at most 16 MB |
//! | `game_abi() -> i32` | 1 |
//! | `game_view() -> i32` | width << 16 \| height of its space, each 1 to 4096 |
//! | `game_start(seats, me)` | `me` is −1 for someone who watches |
//! | `game_inbox() -> i32` | where in its memory 4096 bytes of a message may be written |
//! | `game_message(seat, len)` | a message from `seat`, checked, in the table's order, its own included |
//! | `game_input(kind, x, y, key)` | pointer and keys, in its units (`runtime::input`): 1 the pointer moved, 2 pressed, 3 let go of, 4 a key pressed, 5 a key let go of, 6 the wheel, 7 the window's language (`key` 0 English, 1 German; said once, at the start) |
//! | `game_frame(now_ms: i64) -> i32` | bit 0: call again soon; bit 1: waiting for this client |
//!
//! | import (module `schatter`) | |
//! |---|---|
//! | `draw(ptr, len)` | a list of shapes (`shapes`), during `game_frame` |
//! | `send(ptr, len) -> i32` | to everyone at the table, at most 4096 bytes; 1 taken, 0 refused (rate) |
//! | `log(ptr, len)` | a line of at most 256 bytes, at most 5 a second |
//! | `finish(ptr, len)` | the game is over; a line to show |
//! | `random(ptr, len)` | at most 256 bytes this machine made up, for keys and commitments, never for shared state |
//! | `sound(kind, volume)` | one of the host's sounds (`sound::Kind`: 1 ball on ball, 2 cushion, 3 pocket, 4 cue), volume 1 to 1000; at most 16 at once and 60 a second, the rest unheard; a kind there is not is nothing |
//!
//! | `load(ptr, cap) -> i32` | writes the app's blob, at most `cap` bytes; its length, 0 for none, −1 when it is longer than `cap`; costs a full 64 kB of fuel whatever `cap` is |
//! | `save(ptr, len) -> i32` | keeps `len` bytes (at most 64 kB; 0 forgets) on this machine; 1 kept, 0 refused (rate, the disk, or a module that may keep nothing) |
//!
//! `load` and `save` are an app's (`docs/design/apps-proposal.md` §4.1):
//! only this host has them, and what is saved is never shared state.
//! Input kind 8 is a typed character (`key` a Unicode scalar value), and
//! keys 8, 9 and 127 of kind 4 are Backspace, Tab and Delete. A module may
//! say what it is in a custom section (`manifest`).
//!
//! A module needs none of the imports; `sound` came after the others, in
//! the same version: a host without it refuses a module that asks for it.
//! Input kinds 5 and 7 came later too: a game leaves aside a kind it does
//! not know, and an older host never sends them.

pub mod blob;
pub mod manifest;
pub mod runtime;
pub mod seal;
pub mod shapes;
pub mod sound;
pub mod table;

pub use blob::Blob;
pub use manifest::About;
pub use runtime::{Ends, FRAME_AGAIN, FRAME_BEHIND, FRAME_YOUR_TURN, Game, ends, input};
pub use shapes::Shape;
pub use sound::{Kind, Sound};
pub use table::{Event, GameHandle, Inlet, Input, Link, Loopback, Picture, Setup, hot_seat};

/// Eight-ball for two, built from `games/pool` by `games/pool/build.sh`.
pub static POOL: &[u8] = include_bytes!("../modules/pool.wasm");
/// Its SHA-256 as the build wrote it, which invitations will name.
pub const POOL_SHA256: &str = include_str!("../modules/pool.wasm.sha256");

/// Schrottdrift, artillery turn by turn for two to eight, built from
/// `games/schrottdrift` by `games/schrottdrift/build.sh`.
pub static SCHROTTDRIFT: &[u8] = include_bytes!("../modules/schrottdrift.wasm");
pub const SCHROTTDRIFT_SHA256: &str = include_str!("../modules/schrottdrift.wasm.sha256");
