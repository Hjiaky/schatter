//! The core of a Schatter client, for whatever is built around it: a
//! desktop app, a bot, a command line.
//!
//! - [`Identity`]: the key a user is, and the file the web client shares it in.
//! - [`Session`]: one connection to one server. It makes the server prove
//!   its key, logs in, signs what is sent and checks every signature that
//!   comes back.
//! - [`State`]: what a client knows about a server, kept up from the frames.
//! - [`wire`]: the frames of the protocol.
//! - [`verify`]: the signature checks, for whoever keeps messages.
//! - [`ephemeral`]: messages kept by nobody, and their files on the way in.
//! - [`panel`]: what a bot shows beyond text, read strictly and built to be sent.
//! - [`press`]: a button of a panel pressed: sent signed, checked when it comes.
//! - [`command`]: the commands a bot declares, and a command as a message runs it.
//! - [`voice`]: a voice connection: microphone, the others' voices, screens.
//! - [`http`]: plain HTTP to a server, for pictures, files and uploads.
//!
//! The server is trusted no further than it trusts a client. Nothing a
//! server, a network or a file hands this crate makes it panic; everything
//! it keeps has an end; what goes wrong comes back as an [`Error`].

mod address;
pub mod command;
pub mod ephemeral;
mod error;
pub mod http;
mod identity;
pub mod panel;
pub mod press;
mod session;
pub mod state;
mod tls;
pub mod verify;
pub mod voice;
pub mod wire;

pub use address::Address;
pub use error::{Error, Result};
pub use identity::Identity;
pub use panel::Panel;
pub use session::{Closed, Event, Handle, Options, Session, Timeouts, new_id};
pub use state::State;
