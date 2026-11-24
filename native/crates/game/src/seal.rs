//! Signing what a game sends and checking what arrives.
//!
//! A game hands over bytes; the host numbers them per sender and signs
//! `schatter-game-v1` (`schatter_proto::game_payload`) with the player's
//! identity, never a string the game chose. On the wire a sealed message
//! is one version byte, the number (8 bytes, little-endian), the
//! signature (64 bytes) and then the game's bytes. Who sent it is not in
//! it: the relay says that (`from`, set by the server from the
//! connection), and the signature has to match.

use std::collections::HashMap;

use schatter_core::Identity;
use sha2::{Digest, Sha256};

use crate::runtime::ends;

const VERSION: u8 = 1;
const HEAD: usize = 1 + 8 + 64;
/// The largest sealed message.
pub const MAX_SEALED: usize = HEAD + ends::MESSAGE;

/// What one table is: the payload names all of it, so a message cannot be
/// replayed at another table, server or game.
#[derive(Clone, Debug)]
pub struct Context {
    pub server: String,
    pub table: String,
    /// Hex SHA-256 of the module's bytes.
    pub module: String,
}

impl Context {
    fn payload(&self, n: u64, data: &[u8]) -> String {
        schatter_proto::game_payload(
            &self.server,
            &self.table,
            &self.module,
            n,
            &hex::encode(Sha256::digest(data)),
        )
    }
}

/// Seals `data` as message `n` of `identity`.
pub fn seal(context: &Context, identity: &Identity, n: u64, data: &[u8]) -> Vec<u8> {
    let sig = identity.sign(&context.payload(n, data));
    let mut sig_bytes = [0u8; 64];
    // An identity's signature is always 128 hex digits.
    let _ = hex::decode_to_slice(&sig, &mut sig_bytes);
    let mut out = Vec::with_capacity(HEAD + data.len());
    out.push(VERSION);
    out.extend_from_slice(&n.to_le_bytes());
    out.extend_from_slice(&sig_bytes);
    out.extend_from_slice(data);
    out
}

/// Why an arriving message was not given to the game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Not a sealed message of this version, or too long.
    Malformed,
    /// From nobody at a seat.
    NotSeated,
    BadSignature,
    /// A number already seen: a repeat or a replay.
    Repeat,
    /// A number further on than the next one: messages were lost.
    Gap {
        expected: u64,
        got: u64,
    },
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::Malformed => f.write_str("a game message that does not read"),
            Refused::NotSeated => f.write_str("a game message from someone without a seat"),
            Refused::BadSignature => f.write_str("a game message not signed by its sender"),
            Refused::Repeat => f.write_str("a game message that came twice"),
            Refused::Gap { expected, got } => {
                write!(
                    f,
                    "game messages were lost ({expected} expected, {got} came)"
                )
            }
        }
    }
}

/// Checks arriving messages: the seat of the sender, the signature, and
/// that each sender's numbers go 1, 2, 3, … without a gap or a repeat.
pub struct Checker {
    context: Context,
    seats: Vec<String>,
    next: HashMap<String, u64>,
}

impl Checker {
    /// `seats` are identity keys (hex), in seat order.
    pub fn new(context: Context, seats: Vec<String>) -> Self {
        Self {
            context,
            seats,
            next: HashMap::new(),
        }
    }

    /// The seat and the game's bytes of a message the relay says came
    /// from `from`.
    pub fn open<'a>(&mut self, from: &str, sealed: &'a [u8]) -> Result<(u32, &'a [u8]), Refused> {
        if sealed.len() < HEAD || sealed.len() > MAX_SEALED || sealed[0] != VERSION {
            return Err(Refused::Malformed);
        }
        let seat = self
            .seats
            .iter()
            .position(|s| s == from)
            .ok_or(Refused::NotSeated)?;
        let mut n = [0u8; 8];
        n.copy_from_slice(&sealed[1..9]);
        let n = u64::from_le_bytes(n);
        let sig = hex::encode(&sealed[9..HEAD]);
        let data = &sealed[HEAD..];
        if !schatter_proto::verify(from, &self.context.payload(n, data), &sig) {
            return Err(Refused::BadSignature);
        }
        let expected = self.next.get(from).copied().unwrap_or(1);
        if n < expected {
            return Err(Refused::Repeat);
        }
        if n > expected {
            return Err(Refused::Gap { expected, got: n });
        }
        self.next
            .insert(from.to_owned(), expected.saturating_add(1));
        Ok((seat as u32, data))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context() -> Context {
        Context {
            server: "srv".into(),
            table: "table000000000001".into(),
            module: "ab".repeat(32),
        }
    }

    #[test]
    fn what_is_sealed_opens_once_in_order() {
        let (a, b) = (
            Identity::generate("a").unwrap(),
            Identity::generate("b").unwrap(),
        );
        let mut checker = Checker::new(context(), vec![a.id().into(), b.id().into()]);
        let m1 = seal(&context(), &b, 1, b"shot");
        let m2 = seal(&context(), &b, 2, b"again");
        assert_eq!(checker.open(b.id(), &m1), Ok((1, &b"shot"[..])));
        assert_eq!(checker.open(b.id(), &m1), Err(Refused::Repeat));
        assert_eq!(checker.open(b.id(), &m2), Ok((1, &b"again"[..])));
        // Seat 0 counts on its own.
        assert_eq!(
            checker.open(a.id(), &seal(&context(), &a, 1, b"")),
            Ok((0, &b""[..]))
        );
    }

    #[test]
    fn what_is_not_right_is_refused() {
        let (a, b, c) = (
            Identity::generate("a").unwrap(),
            Identity::generate("b").unwrap(),
            Identity::generate("c").unwrap(),
        );
        let mut checker = Checker::new(context(), vec![a.id().into(), b.id().into()]);
        let good = seal(&context(), &a, 1, b"shot");
        // Said to be from someone else, or from someone without a seat.
        assert_eq!(checker.open(b.id(), &good), Err(Refused::BadSignature));
        assert_eq!(
            checker.open(c.id(), &seal(&context(), &c, 1, b"x")),
            Err(Refused::NotSeated)
        );
        assert_eq!(checker.open("not hex", &good), Err(Refused::NotSeated));
        // Changed on the way.
        let mut changed = good.clone();
        *changed.last_mut().unwrap() ^= 1;
        assert_eq!(checker.open(a.id(), &changed), Err(Refused::BadSignature));
        let mut renumbered = good.clone();
        renumbered[1] = 2;
        assert_eq!(
            checker.open(a.id(), &renumbered),
            Err(Refused::BadSignature)
        );
        // Made for another table, server or game.
        for other in [
            Context {
                table: "table000000000002".into(),
                ..context()
            },
            Context {
                server: "other".into(),
                ..context()
            },
            Context {
                module: "cd".repeat(32),
                ..context()
            },
        ] {
            assert_eq!(
                checker.open(a.id(), &seal(&other, &a, 1, b"shot")),
                Err(Refused::BadSignature)
            );
        }
        // Not a sealed message at all.
        for bad in [vec![], vec![1; 10], vec![2; 80], vec![1; MAX_SEALED + 1]] {
            assert_eq!(checker.open(a.id(), &bad), Err(Refused::Malformed));
        }
        // Too far on.
        assert_eq!(
            checker.open(a.id(), &seal(&context(), &a, 5, b"shot")),
            Err(Refused::Gap {
                expected: 1,
                got: 5
            })
        );
        // None of that moved the count.
        assert_eq!(checker.open(a.id(), &good), Ok((0, &b"shot"[..])));
    }
}
