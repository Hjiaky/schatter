//! Identity primitives. Users and servers are Ed25519 key pairs; an id is the
//! lowercase hex public key. Everything that is signed is a newline separated
//! UTF-8 string with a versioned domain prefix, so a signature made for one
//! purpose can never be replayed for another.

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};

pub fn random_bytes<const N: usize>() -> [u8; N] {
    let mut buf = [0u8; N];
    getrandom::fill(&mut buf).expect("operating system RNG unavailable");
    buf
}

pub fn random_hex<const N: usize>() -> String {
    hex::encode(random_bytes::<N>())
}

/// Short human-typable token (invite codes, claim tokens). 60 bits of entropy.
pub fn random_code() -> String {
    const ALPHABET: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789";
    random_bytes::<12>()
        .iter()
        .map(|b| ALPHABET[(*b as usize) % ALPHABET.len()] as char)
        .collect()
}

pub fn server_proof_payload(client_nonce: &str, server_nonce: &str) -> String {
    format!("schatter-server-v1\n{client_nonce}\n{server_nonce}")
}

pub fn auth_payload(server_id: &str, host: &str, server_nonce: &str) -> String {
    format!("schatter-auth-v1\n{server_id}\n{host}\n{server_nonce}")
}

/// `content` is last and may contain newlines; every other field is validated
/// to never contain one, so the encoding is unambiguous.
pub fn message_payload(server_id: &str, channel: &str, id: &str, ts: i64, content: &str) -> String {
    format!("schatter-msg-v1\n{server_id}\n{channel}\n{id}\n{ts}\n{content}")
}

/// A message that carries `meta`. `meta` is compact JSON and validated to
/// hold no newline, so `content` still starts at a known place.
pub fn message_payload_v2(
    server_id: &str,
    channel: &str,
    id: &str,
    ts: i64,
    meta: &str,
    content: &str,
) -> String {
    format!("schatter-msg-v2\n{server_id}\n{channel}\n{id}\n{ts}\n{meta}\n{content}")
}

/// An edit replaces text and metadata; `meta` is empty when there is none.
pub fn edit_payload(
    server_id: &str,
    channel: &str,
    id: &str,
    ts: i64,
    meta: &str,
    content: &str,
) -> String {
    format!("schatter-edit-v1\n{server_id}\n{channel}\n{id}\n{ts}\n{meta}\n{content}")
}

/// Adding (`on`) or taking back a reaction to a message.
pub fn react_payload(
    server_id: &str,
    channel: &str,
    id: &str,
    ts: i64,
    on: bool,
    emoji: &str,
) -> String {
    let sign = if on { '+' } else { '-' };
    format!("schatter-react-v1\n{server_id}\n{channel}\n{id}\n{ts}\n{sign}\n{emoji}")
}

/// Whoever deletes a message (its author or a moderator) states so.
pub fn delete_payload(server_id: &str, channel: &str, id: &str, ts: i64) -> String {
    format!("schatter-del-v1\n{server_id}\n{channel}\n{id}\n{ts}")
}

/// An action (`act` frame): the actor states `act`, once, to this server.
pub fn act_payload(server_id: &str, id: &str, ts: i64, act: &str) -> String {
    format!("schatter-act-v1\n{server_id}\n{id}\n{ts}\n{act}")
}

/// Hex digits in the id of a direct-message channel.
pub const DM_CHANNEL_ID_LEN: usize = 24;

/// The id of the direct-message channel of two members: the same for both,
/// and nothing has to be created or looked up to know it.
pub fn dm_channel_id(server_id: &str, a: &str, b: &str) -> String {
    use sha2::Digest;
    let (low, high) = if a <= b { (a, b) } else { (b, a) };
    let digest = sha2::Sha256::digest(format!("schatter-dm-v1\n{server_id}\n{low}\n{high}"));
    hex::encode(&digest[..DM_CHANNEL_ID_LEN / 2])
}

pub fn is_hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Verify `sig_hex` over `payload` by the key `pubkey_hex`.
pub fn verify(pubkey_hex: &str, payload: &str, sig_hex: &str) -> bool {
    if !is_hex(pubkey_hex, 64) || !is_hex(sig_hex, 128) {
        return false;
    }
    let mut pk = [0u8; 32];
    let mut sig = [0u8; 64];
    if hex::decode_to_slice(pubkey_hex, &mut pk).is_err()
        || hex::decode_to_slice(sig_hex, &mut sig).is_err()
    {
        return false;
    }
    let Ok(key) = VerifyingKey::from_bytes(&pk) else {
        return false;
    };
    key.verify_strict(payload.as_bytes(), &Signature::from_bytes(&sig))
        .is_ok()
}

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
    fn a_dm_channel_is_the_same_from_both_sides() {
        let id = dm_channel_id("srv", "aa", "bb");
        assert_eq!(id, dm_channel_id("srv", "bb", "aa"));
        assert_eq!(id.len(), 24);
        assert_ne!(id, dm_channel_id("other", "aa", "bb"));
        assert_ne!(id, dm_channel_id("srv", "aa", "cc"));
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
