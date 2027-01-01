//! Everything that can go wrong, as values. Nothing in this crate panics on
//! what a server, a network or a file hands it.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The address is not one this client can connect to.
    Address(String),
    /// The network: no route, refused, reset, TLS.
    Network(String),
    /// Something took longer than it may.
    Timeout(&'static str),
    /// The server did not prove that it holds the key it names.
    ServerProof,
    /// The server at this address is not the one that was there before.
    ServerChanged { expected: String, found: String },
    /// The server speaks a protocol version this client does not.
    Version(u32),
    /// The server said no, in its own words (`code` is stable, `message`
    /// is for people).
    Refused { code: String, message: String },
    /// The server said something that makes no sense where it said it.
    Protocol(String),
    /// The connection is gone.
    Closed,
    /// The identity file is not one, or needs a key.
    Identity(crate::idfile::Problem),
    /// What was to be sent cannot be: too long, wrong form.
    Invalid(&'static str),
    /// Words that were to go into a conversation nothing goes into in the
    /// clear any more, with nobody known to seal them for: they stay here
    /// ([`crate::dm::Pins`]).
    InDoubt,
    /// Another conversation, where as many are known as can be: until the
    /// program is started again.
    ManyTalks,
    /// It would name an encrypted channel, and say there what no server is to
    /// read, or something encrypted channels do not have yet: a file, a game, a
    /// call. **It was not sent and never will be, and the connection is well**:
    /// only [`Error::Closed`] says that one is gone. Whoever waits for an
    /// answer, or for the next connection to try again, would wait for ever.
    Unsealed,
    /// This program keeps no keys of encrypted channels on this server
    /// ([`crate::Options::devices`]), so nothing can be written there.
    NoDevice,
    /// The voice engine.
    Voice(String),
    /// The operating system has no random numbers.
    Random,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Address(why) => write!(f, "not an address to connect to: {why}"),
            Error::Network(why) => write!(f, "network: {why}"),
            Error::Timeout(what) => write!(f, "timed out: {what}"),
            Error::ServerProof => write!(f, "the server did not prove its key"),
            Error::ServerChanged { expected, found } => write!(
                f,
                "this is not the server that was here before (expected {expected}, found {found})"
            ),
            Error::Version(v) => write!(f, "the server speaks protocol version {v}"),
            Error::Refused { code, message } => write!(f, "refused ({code}): {message}"),
            Error::Protocol(why) => write!(f, "the server broke the protocol: {why}"),
            Error::Closed => write!(f, "the connection is closed"),
            Error::Identity(why) => write!(f, "{why}"),
            Error::Invalid(why) => write!(f, "cannot be sent: {why}"),
            Error::InDoubt => write!(
                f,
                "not sent: this conversation is encrypted, and the server does not say who it is with"
            ),
            Error::ManyTalks => write!(f, "more conversations than can be known at once"),
            Error::Unsealed => write!(f, "not sent: this cannot go into an encrypted channel"),
            Error::NoDevice => write!(f, "this program cannot write in encrypted channels here"),
            Error::Voice(why) => write!(f, "voice: {why}"),
            Error::Random => write!(f, "the operating system has no random numbers"),
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

/// At most `max` bytes of `text`, cut where a character ends: what a server
/// says is quoted, never passed on whole.
pub(crate) fn brief(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    let mut end = max;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &text[..end])
}
