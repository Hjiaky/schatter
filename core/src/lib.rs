//! The core of a Schatter client, for whatever is built around it: a
//! desktop app, a bot, a command line.
//!
//! - [`Identity`]: the key a user is, and the file the web client shares it in.
//! - [`Session`]: one connection to one server. It makes the server prove
//!   its key, logs in, signs what is sent and checks every signature that
//!   comes back.
//! - [`wire`]: the frames of the protocol.
//! - [`verify`]: the signature checks, for whoever keeps messages.
//! - [`voice`]: a voice connection: microphone, the others' voices, screens.
//!
//! The server is trusted no further than it trusts a client. Nothing a
//! server, a network or a file hands this crate makes it panic; everything
//! it keeps has an end; what goes wrong comes back as an [`Error`].

mod address;
mod error;
mod identity;
mod session;
mod tls;
pub mod verify;
pub mod voice;
pub mod wire;

pub use address::Address;
pub use error::{Error, Result};
pub use identity::Identity;
pub use session::{Closed, Event, Handle, Options, Session, Timeouts};
