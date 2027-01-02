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
    /// No authority vouches for this server's certificate and the key `found`
    /// does, which nobody has confirmed yet. Connecting with that key as
    /// [`crate::Options::expect_server`] is the person's word for it.
    NewServer { found: String },
    /// This server was connected to on its key's word for its certificate,
    /// and there is no such word for the one that is shown now.
    NotVouched,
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
            Error::NewServer { found } => write!(
                f,
                "no authority vouches for this server, only its own key, {found}"
            ),
            Error::NotVouched => {
                write!(f, "the server's key no longer vouches for its certificate")
            }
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
