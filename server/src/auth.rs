//! Identity primitives. Users and servers are Ed25519 key pairs; an id is the
//! lowercase hex public key. Everything that is signed is a newline separated
//! UTF-8 string with a versioned domain prefix, so a signature made for one
//! purpose can never be replayed for another.

use ed25519_dalek::{Signer, SigningKey};

pub fn random_bytes<const N: usize>() -> [u8; N] {
    let mut buf = [0u8; N];
    // Without the system's randomness there is no key, no nonce and no id
    // that could be trusted, and nothing to go on with: the one place
    // where ending is the answer.
    #[allow(clippy::expect_used)]
    getrandom::fill(&mut buf).expect("operating system RNG unavailable");
    buf
}

pub fn random_hex<const N: usize>() -> String {
    hex::encode(random_bytes::<N>())
}

/// The letters of [`random_code`]: no 0/o, 1/i/l to mix up.
const CODE_ALPHABET: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789";
const CODE_LEN: usize = 12;

/// Short human-typable token (invite codes, claim tokens). 60 bits of entropy.
pub fn random_code() -> String {
    const ALPHABET: &[u8] = CODE_ALPHABET;
    random_bytes::<CODE_LEN>()
        .iter()
        .map(|b| ALPHABET[(*b as usize) % ALPHABET.len()] as char)
        .collect()
}

/// Whether `s` has the form of a code [`random_code`] makes. Whatever does
/// not is no code there could be, and is refused before anything is asked.
pub fn is_code(s: &str) -> bool {
    s.len() == CODE_LEN && s.bytes().all(|b| CODE_ALPHABET.contains(&b))
}

pub use schatter_proto::{
    DM_CHANNEL_ID_LEN, act_payload, auth_payload, commands_payload, delete_payload, dm_channel_id,
    edit_payload, ephemeral_payload, is_hex, message_payload, message_payload_v2, one_line,
    poke_payload, press_payload, react_payload, server_proof_payload, verify,
};

/// The server's own identity.
pub struct ServerKey {
    key: SigningKey,
    id: String,
}

impl ServerKey {
    pub fn generate() -> Self {
        Self::from_secret(random_bytes::<32>())
    }

    pub fn from_secret(secret: [u8; 32]) -> Self {
        let key = SigningKey::from_bytes(&secret);
        let id = hex::encode(key.verifying_key().to_bytes());
        Self { key, id }
    }

    pub fn from_secret_hex(s: &str) -> Option<Self> {
        let mut secret = [0u8; 32];
        hex::decode_to_slice(s, &mut secret).ok()?;
        Some(Self::from_secret(secret))
    }

    pub fn secret_hex(&self) -> String {
        hex::encode(self.key.to_bytes())
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn sign(&self, payload: &str) -> String {
        hex::encode(self.key.sign(payload.as_bytes()).to_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_and_verify_roundtrip() {
        let key = ServerKey::generate();
        let payload = message_payload("srv", "chan", "id", 42, "hello\nworld");
        let sig = key.sign(&payload);
        assert!(verify(key.id(), &payload, &sig));
        assert!(!verify(key.id(), &format!("{payload}!"), &sig));
        let other = ServerKey::generate();
        assert!(!verify(other.id(), &payload, &sig));
    }

    #[test]
    fn rejects_malformed_input() {
        let key = ServerKey::generate();
        let sig = key.sign("x");
        assert!(!verify("zz", "x", &sig));
        assert!(!verify(key.id(), "x", "abcd"));
        assert!(!verify(&key.id().to_uppercase(), "x", &sig));
    }

    #[test]
    fn key_survives_hex_roundtrip() {
        let key = ServerKey::generate();
        let again = ServerKey::from_secret_hex(&key.secret_hex()).unwrap();
        assert_eq!(key.id(), again.id());
    }

    // fix-01: codes
    #[test]
    fn only_what_could_be_a_code_is_one() {
        for _ in 0..100 {
            assert!(is_code(&random_code()));
        }
        assert!(is_code("abcdefghjkmn"));
        for bad in [
            "",
            "abcdefghjkm",
            "abcdefghjkmnp",
            "ABCDEFGHJKMN",
            "abcdefghjkm0",
            "abcdefghjkmi",
            "abcdefghjkm ",
            "abcdefghjkmé",
        ] {
            assert!(!is_code(bad), "{bad:?}");
        }
        assert!(!is_code(&"a".repeat(300_000)));
    }

    #[test]
    fn codes_are_typable() {
        let code = random_code();
        assert_eq!(code.len(), 12);
        assert!(
            code.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        );
    }
}
