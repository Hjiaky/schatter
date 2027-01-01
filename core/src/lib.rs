//! The core of a Schatter client, for whatever is built around it: a
//! desktop app, a bot, a command line.
//!
//! - [`Identity`]: the key a user is, and the file the clients share it in.
//! - [`IdentityFile`]: that file, with a password on it or without.
//! - [`Session`]: one connection to one server. It makes the server prove
//!   its key, logs in, signs what is sent and checks every signature that
//!   comes back.
//! - [`State`]: what a client knows about a server, kept up from the frames.
//! - [`wire`]: the frames of the protocol.
//! - [`verify`]: the signature checks, for whoever keeps messages.
//! - [`dm`]: conversations sealed between their two people.
//! - [`enc`]: encrypted channels, and [`Devices`], where their keys are kept.
//! - [`ephemeral`]: messages kept by nobody, and their files on the way in.
//! - [`voice`]: a voice connection: microphone, the others' voices, screens.
//! - [`http`]: plain HTTP to a server, for pictures, files and uploads.
//!
//! The server is trusted no further than it trusts a client. Nothing a
//! server, a network or a file hands this crate makes it panic; everything
//! it keeps has an end; what goes wrong comes back as an [`Error`].

mod address;
mod devices;
pub mod dm;
pub mod enc;
pub mod ephemeral;
mod error;
pub mod http;
mod identity;
pub mod idfile;
pub mod layers;
pub mod lifeline;
mod session;
pub mod state;
mod tls;
pub mod verify;
pub mod voice;
pub mod wire;

pub use address::{Address, private_host};
pub use devices::Devices;
pub use dm::{Pins, Seal};
pub use error::{Error, Result};
pub use identity::Identity;
pub use idfile::IdentityFile;
pub use session::{Closed, Event, Handle, Options, Session, Timeouts, new_id};
pub use state::State;
