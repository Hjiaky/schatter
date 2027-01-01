//! How a text is sealed, in a direct message (`core/src/dm.rs`) and in an
//! encrypted channel alike: XChaCha20-Poly1305 over the text and what of its
//! `meta` is content, filled up to one of nine sizes. What a seal is bound
//! to is the caller's to say.
//!
//! `core/tests/dm-vectors.json` holds this and the web client to the same
//! bytes, and `mls/tests/vectors/` the channels.

use std::fmt;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use schatter_proto as proto;
use serde_json::{Map, Value};
use zeroize::Zeroizing;

pub const NONCE: usize = 24;
/// A file is filled up to a multiple of this before it is sealed.
const FILE_STEP: usize = 16 * 1024;
/// Characters of a text, as a server allows in the clear
/// (`MAX_CONTENT_LEN` there): of a sealed one it cannot count them.
pub const MAX_CHARS: usize = 4000;
/// Bytes of the `meta` inside, as a server allows outside.
const MAX_INNER_META: usize = 4096;

/// The bytes a file of `size` takes once it is sealed.
pub fn sealed_file_len(size: u64) -> u64 {
    let step = FILE_STEP as u64;
    size.div_ceil(step)
        .saturating_mul(step)
        .saturating_add(proto::SEAL_LEN as u64)
}

/// A key to seal and to open with.
#[derive(Clone)]
pub struct Sealer(Zeroizing<[u8; 32]>);

impl fmt::Debug for Sealer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Sealer")
    }
}

impl Sealer {
    pub fn new(key: Zeroizing<[u8; 32]>) -> Self {
        Self(key)
    }

    pub(crate) fn key(&self) -> &[u8; 32] {
        &self.0
    }

    fn put(&self, bound: &str, plain: &[u8], nonce: [u8; NONCE]) -> Option<Vec<u8>> {
        let sealed = XChaCha20Poly1305::new(&Key::from(*self.0))
            .encrypt(
                &XNonce::from(nonce),
                Payload {
                    msg: plain,
                    aad: bound.as_bytes(),
                },
            )
            .ok()?;
        let mut out = nonce.to_vec();
        out.extend_from_slice(&sealed);
        Some(out)
    }

    fn take(&self, bound: &str, sealed: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
        let (nonce, sealed) = sealed.split_first_chunk::<NONCE>()?;
        XChaCha20Poly1305::new(&Key::from(*self.0))
            .decrypt(
                &XNonce::from(*nonce),
                Payload {
                    msg: sealed,
                    aad: bound.as_bytes(),
                },
            )
            .ok()
            .map(Zeroizing::new)
    }

    /// A text with the part of its `meta` that goes inside, sealed under a
    /// nonce of the caller's, which for anything but a test is chance.
    /// `None` for more than fits.
    pub fn seal_text(
        &self,
        bound: &str,
        meta: &str,
        text: &str,
        nonce: [u8; NONCE],
    ) -> Option<String> {
        if !proto::one_line(meta) || text.chars().count() > MAX_CHARS {
            return None;
        }
        let len = meta.len().checked_add(1)?.checked_add(text.len())?;
        let need = len.checked_add(2)?;
        let size = *proto::SEALED_SIZES.iter().find(|size| need <= **size)?;
        let mut plain = Zeroizing::new(Vec::with_capacity(size));
        plain.extend_from_slice(&u16::try_from(len).ok()?.to_be_bytes());
        plain.extend_from_slice(meta.as_bytes());
        plain.push(b'\n');
        plain.extend_from_slice(text.as_bytes());
        plain.resize(size, 0);
        self.put(bound, &plain, nonce)
            .map(|sealed| STANDARD.encode(sealed))
    }

    /// The `meta` and the text inside, or `None` for whatever is not a text
    /// sealed for this. What is inside is held to what a server holds a
    /// sender to: nobody else could.
    pub fn open_text(&self, bound: &str, content: &str) -> Option<(String, String)> {
        if content.len() > proto::MAX_SEALED_LEN {
            return None;
        }
        let sealed = STANDARD.decode(content).ok()?;
        if !proto::sealed_len_ok(sealed.len()) {
            return None;
        }
        let plain = self.take(bound, &sealed)?;
        let (len, rest) = plain.split_first_chunk::<2>()?;
        let (inside, padding) = rest.split_at_checked(usize::from(u16::from_be_bytes(*len)))?;
        if padding.iter().any(|b| *b != 0) {
            return None;
        }
        let (meta, text) = std::str::from_utf8(inside).ok()?.split_once('\n')?;
        fits(meta, text).then(|| (meta.to_owned(), text.to_owned()))
    }

    /// A file, filled up and sealed whole.
    pub fn seal_file(&self, bound: &str, data: &[u8], nonce: [u8; NONCE]) -> Option<Vec<u8>> {
        let mut plain = Vec::with_capacity(data.len().div_ceil(FILE_STEP) * FILE_STEP);
        plain.extend_from_slice(data);
        plain.resize(plain.capacity(), 0);
        self.put(bound, &plain, nonce)
    }

    /// The file of `size` bytes inside.
    pub fn open_file(&self, bound: &str, size: u64, sealed: &[u8]) -> Option<Vec<u8>> {
        if sealed_file_len(size) != sealed.len() as u64 {
            return None;
        }
        let mut plain = self.take(bound, sealed)?;
        let (_, padding) = plain.split_at_checked(usize::try_from(size).ok()?)?;
        if padding.iter().any(|b| *b != 0) {
            return None;
        }
        plain.truncate(usize::try_from(size).ok()?);
        Some(std::mem::take(&mut *plain))
    }
}

/// Whether a text opens once it is sealed. To be asked before anything goes
/// out, or it would open for nobody.
pub fn fits(meta: &str, text: &str) -> bool {
    proto::one_line(meta)
        && meta.len() <= MAX_INNER_META
        && !text.contains('\0')
        && text.chars().count() <= MAX_CHARS
}

/// Whether `text` says nothing: white space alone, by what either client
/// takes for it (U+FEFF is none in Rust, U+0085 none in JavaScript).
pub fn blank(text: &str) -> bool {
    text.chars().all(|c| c.is_whitespace() || c == '\u{feff}')
}

/// A whole number, however it is written: JavaScript does not tell `1.0`
/// from `1`.
pub fn whole(v: &Value) -> Option<u64> {
    const MOST: f64 = 9_007_199_254_740_991.0;
    v.as_u64().or_else(|| {
        let f = v.as_f64()?;
        (f.fract() == 0.0 && (0.0..=MOST).contains(&f)).then_some(f as u64)
    })
}

pub fn object(meta: &str) -> Option<Map<String, Value>> {
    match serde_json::from_str(meta) {
        Ok(Value::Object(map)) => Some(map),
        _ => None,
    }
}

/// The `re` of a `meta`, for one that is not to be opened.
pub fn answers(map: &Map<String, Value>) -> Option<(String, Value)> {
    map.get("re")
        .filter(|re| re.is_string())
        .map(|re| ("re".to_owned(), re.clone()))
}

pub fn meta_of(map: Map<String, Value>) -> Option<String> {
    (!map.is_empty()).then(|| Value::Object(map).to_string())
}

/// What of a message's `meta` goes inside: the keys in `names`, as one line,
/// or nothing.
pub fn inner(map: &mut Map<String, Value>, names: &[&str]) -> String {
    let inner: Map<String, Value> = names
        .iter()
        .filter_map(|key| map.remove_entry(*key))
        .collect();
    meta_of(inner).unwrap_or_default()
}

/// The `meta` outside and the one inside put together again, as a message
/// that was never sealed has them.
pub fn joined(outer: &Map<String, Value>, inner: &str, names: &[&str]) -> Option<Option<String>> {
    let mut map: Map<String, Value> = if inner.is_empty() {
        Map::new()
    } else {
        let mut inner = object(inner)?;
        names
            .iter()
            .filter_map(|key| inner.remove_entry(*key))
            .collect()
    };
    map.extend(answers(outer));
    Some(meta_of(map))
}
