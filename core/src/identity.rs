//! You are a key, not an account. The identity is an Ed25519 key pair made
//! on this device; its public half, in hex, is the user id on every server.

use std::fmt;

use ed25519_dalek::{Signer, SigningKey};
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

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

/// The file the web client exports and imports.
#[derive(Serialize, Deserialize)]
struct IdentityFile {
    #[serde(rename = "type")]
    kind: String,
    v: u32,
    secret: String,
    #[serde(default)]
    name: String,
}

/// Longest identity file read: far more than one ever has.
const MAX_FILE_LEN: usize = 4096;

impl Identity {
    pub fn generate(name: &str) -> Result<Self> {
        Ok(Self::from_secret(random_bytes::<32>()?, name))
    }

    pub fn from_secret(secret: [u8; 32], name: &str) -> Self {
        let key = SigningKey::from_bytes(&secret);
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
            return Err(Error::Identity("the secret is not 64 hex digits"));
        }
        let mut seed = [0u8; 32];
        hex::decode_to_slice(secret, &mut seed)
            .map_err(|_| Error::Identity("the secret is not 64 hex digits"))?;
        Ok(Self::from_secret(seed, name))
    }

    /// The user id: the public key in lowercase hex.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The secret seed in hex. Whoever has it is this user.
    pub fn secret_hex(&self) -> String {
        hex::encode(self.key.to_bytes())
    }

    /// Signs one of the strings of [`schatter_proto`]; the signature in hex.
    pub fn sign(&self, payload: &str) -> String {
        hex::encode(self.key.sign(payload.as_bytes()).to_bytes())
    }

    /// The identity as the file the web client exports, so one identity can
    /// be used from both.
    pub fn export(&self) -> String {
        let file = IdentityFile {
            kind: "schatter-identity".into(),
            v: 1,
            secret: self.secret_hex(),
            name: self.name.clone(),
        };
        // A struct of strings and a number always serializes.
        serde_json::to_string_pretty(&file).unwrap_or_default()
    }

    pub fn import(text: &str) -> Result<Self> {
        if text.len() > MAX_FILE_LEN {
            return Err(Error::Identity("too long to be an identity file"));
        }
        let file: IdentityFile =
            serde_json::from_str(text).map_err(|_| Error::Identity("not an identity file"))?;
        if file.kind != "schatter-identity" || file.v != 1 {
            return Err(Error::Identity("not an identity file of version 1"));
        }
        Self::from_secret_hex(&file.secret, &file.name)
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
        assert!(Identity::import(&" ".repeat(MAX_FILE_LEN + 1)).is_err());
    }

    #[test]
    fn the_secret_is_never_printed() {
        let id = Identity::generate("x").unwrap();
        assert!(!format!("{id:?}").contains(&id.secret_hex()));
    }
}
