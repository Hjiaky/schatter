//! You are a key, not an account. The identity is an Ed25519 key pair made
//! on this device; its public half, in hex, is the user id on every server.

use std::fmt;

use ed25519_dalek::{Signer, SigningKey};
use zeroize::{Zeroize, Zeroizing};

use crate::error::{Error, Result};
use crate::idfile::Problem;

pub(crate) fn random_bytes<const N: usize>() -> Result<[u8; N]> {
    let mut buf = [0u8; N];
    getrandom::fill(&mut buf).map_err(|_| Error::Random)?;
    Ok(buf)
}

pub(crate) fn random_hex<const N: usize>() -> Result<String> {
    Ok(hex::encode(random_bytes::<N>()?))
}

#[derive(Clone)]
pub struct Identity {
    key: SigningKey,
    id: String,
    /// The name to go by where none is set yet.
    pub name: String,
}

/// The longest name a server takes (the server's and the web client's
/// `MAX_NAME_LEN`), in characters.
const MAX_NAME_LEN: usize = 32;

/// A name as it is kept, or none: one no server would take is left out, as
/// the web client does.
pub(crate) fn clean_name(name: &str) -> String {
    let name = name
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if name.chars().count() > MAX_NAME_LEN {
        String::new()
    } else {
        name
    }
}

impl Identity {
    pub fn generate(name: &str) -> Result<Self> {
        let mut secret = random_bytes::<32>()?;
        let identity = Self::from_secret(secret, name);
        secret.zeroize();
        Ok(identity)
    }

    pub fn from_secret(mut secret: [u8; 32], name: &str) -> Self {
        let key = SigningKey::from_bytes(&secret);
        secret.zeroize();
        let id = hex::encode(key.verifying_key().to_bytes());
        Self {
            key,
            id,
            name: name.to_owned(),
        }
    }

    /// From the 64 hex digits of the secret seed.
    pub fn from_secret_hex(secret: &str, name: &str) -> Result<Self> {
        if !schatter_proto::is_hex(secret, 64) {
            return Err(Error::Identity(Problem::Damaged));
        }
        let mut seed = [0u8; 32];
        let read = hex::decode_to_slice(secret, &mut seed);
        let identity = read.is_ok().then(|| Self::from_secret(seed, name));
        seed.zeroize();
        identity.ok_or(Error::Identity(Problem::Damaged))
    }

    /// The user id: the public key in lowercase hex.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The secret seed in hex. Whoever has it is this user.
    pub fn secret_hex(&self) -> String {
        let mut bytes = self.key.to_bytes();
        let text = hex::encode(bytes);
        bytes.zeroize();
        text
    }

    /// Signs one of the strings of [`schatter_proto`]; the signature in hex.
    pub fn sign(&self, payload: &str) -> String {
        hex::encode(self.key.sign(payload.as_bytes()).to_bytes())
    }

    /// The scalar behind the key, for X25519 (`dm.rs`), which clamps it:
    /// the first half of the seed's SHA-512, as Ed25519 has it.
    pub(crate) fn scalar(&self) -> Zeroizing<[u8; 32]> {
        Zeroizing::new(self.key.to_scalar_bytes())
    }

    /// The secret seed: for the box of a file (`idfile.rs`).
    pub(crate) fn seed(&self) -> Zeroizing<[u8; 32]> {
        Zeroizing::new(self.key.to_bytes())
    }
}

/// Never the secret, wherever an identity ends up being printed.
impl fmt::Debug for Identity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Identity")
            .field("id", &self.id)
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_identity_survives_export_and_import() {
        let id = Identity::generate("Olivia").unwrap();
        let again = Identity::import(&id.export()).unwrap();
        assert_eq!(id.id(), again.id());
        assert_eq!(again.name, "Olivia");
        let sig = again.sign("x");
        assert!(schatter_proto::verify(id.id(), "x", &sig));
    }

    #[test]
    fn the_web_clients_file_is_read() {
        let file = r#"{
  "type": "schatter-identity",
  "v": 1,
  "secret": "0101010101010101010101010101010101010101010101010101010101010101",
  "name": "Mo"
}"#;
        let id = Identity::import(file).unwrap();
        assert_eq!(
            id.id(),
            "8a88e3dd7409f195fd52db2d3cba5d72ca6709bf1d94121bf3748801b40f6f5c"
        );
    }

    #[test]
    fn a_name_no_server_takes_is_left_out() {
        let with = |name: &str| {
            let file = serde_json::json!({
                "type": "schatter-identity",
                "v": 1,
                "secret": "0101010101010101010101010101010101010101010101010101010101010101",
                "name": name,
            });
            Identity::import(&file.to_string()).unwrap().name
        };
        assert_eq!(with("  Mo \n\u{7}Li  "), "Mo Li");
        assert_eq!(with(&"x".repeat(32)), "x".repeat(32));
        assert_eq!(with(&"x".repeat(33)), "");
        assert_eq!(with(" \t\u{0} "), "");
    }

    #[test]
    fn what_is_not_an_identity_is_refused() {
        for bad in [
            "",
            "{}",
            "[1,2,3]",
            r#"{"type":"schatter-identity","v":2,"secret":"00","name":""}"#,
            r#"{"type":"other","v":1,"secret":"0101010101010101010101010101010101010101010101010101010101010101"}"#,
            r#"{"type":"schatter-identity","v":1,"secret":"zz"}"#,
            r#"{"type":"schatter-identity","v":1,"secret":"0101010101010101010101010101010101010101010101010101010101010101AB"}"#,
        ] {
            assert!(Identity::import(bad).is_err(), "{bad}");
        }
        assert!(Identity::import(&" ".repeat(crate::idfile::MAX_FILE_LEN + 1)).is_err());
    }

    // fix-06: copies of the secret
    #[test]
    fn a_copy_of_the_secret_is_wiped() {
        let mut copy = [7u8; 32];
        copy.zeroize();
        assert_eq!(copy, [0; 32]);
        // And the identity made from a secret is still that secret's.
        let id = Identity::from_secret([1; 32], "");
        assert_eq!(id.secret_hex(), "01".repeat(32));
        assert!(Identity::from_secret_hex(&"0g".repeat(32), "").is_err());
    }

    #[test]
    fn the_secret_is_never_printed() {
        let id = Identity::generate("x").unwrap();
        assert!(!format!("{id:?}").contains(&id.secret_hex()));
    }
}
