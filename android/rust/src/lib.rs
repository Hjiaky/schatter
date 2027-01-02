//! The Rust side of the Android app: the core every Schatter client in Rust
//! is built on (`core/`), behind a door Kotlin can use.
//!
//! What a server says is held to account in the core and here; Kotlin draws
//! what comes out and says what the person wants. The door is narrow:
//!
//! - [`engine`] runs the connections. It takes commands ([`Cmd`]) and gives
//!   updates ([`Update`]), both as JSON, so that a field added on one side
//!   needs no glue on the other. Each area of the client has a module of its
//!   own with its own commands and updates.
//! - `bounds` holds what is handed over to what a phone can take in.
//! - [`pure`] are questions with an answer and no connection: identities,
//!   links, how a text is marked up.
//! - [`jni`] is the door itself: the functions `Native.kt` declares.
//!
//! Sound and pictures do not go through JSON: see [`voice`]. Nor do the
//! files of ephemeral messages: see [`ephemeral`].

mod bounds;
pub mod chat;
pub mod encrypted;
pub mod engine;
pub mod ephemeral;
mod jni;
mod marks;
/// The parser of the native client, from where it lives: one reading of a
/// message for both.
#[allow(dead_code)]
#[path = "../../../native/src/ui/markup.rs"]
mod markup;
pub mod media;
pub mod pure;
/// Where reading stopped, as the native client settles it with the server.
#[allow(dead_code)]
#[path = "../../../native/src/readmarks.rs"]
mod readmarks;
/// When a lost server is tried again: the native client's schedule, which
/// is the web client's.
#[allow(dead_code)]
#[path = "../../../native/src/retry.rs"]
mod retry;
pub mod skin;
pub mod sounds;
/// How a photo loses where it was taken: the native client's.
#[allow(dead_code)]
#[path = "../../../native/src/strip.rs"]
mod strip;
/// When what happens in the opening of a case, and how it sounds: the
/// native client's, which is the web client's (`client/src/lib/unbox.ts`).
#[allow(dead_code)]
#[path = "../../../native/src/unbox.rs"]
mod unbox;
pub mod upload;
pub mod voice;

pub use engine::{Cmd, Config, Engine, Update};
