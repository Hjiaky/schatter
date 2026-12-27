//! An identity as a file: what every client exports and imports, in two
//! versions, written down with their bytes in `docs/ARCHITECTURE.md` →
//! "Identity files".
//!
//! Version 1 holds the secret as it is. Version 2 holds it in a box
//! (XChaCha20-Poly1305) that a key opens, and says where the key is from
//! (`kdf`): a password, by way of Argon2id, or a random key that a system's
//! keyring keeps. The first is a file to carry around. The second is how a
//! program keeps an identity on its own disk, and opens nowhere else.
//!
//! A file is input from anywhere: what it says of its cost is held to
//! limits before anything is worked out.

use std::fmt;
use std::sync::Mutex;

use argon2::{Algorithm, Argon2, Block, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;
use zeroize::{Zeroize, Zeroizing};

use crate::identity::{Identity, clean_name, random_bytes};

const TYPE: &str = "schatter-identity";

/// Longest identity file read: far more than one ever has.
pub const MAX_FILE_LEN: usize = 4096;

/// A password's length in characters, after normalization. The upper end
/// is refused and never cut to: a password cut on the way in would open
/// nothing on a client that does not cut.
pub const MIN_PASSWORD: usize = 8;
pub const MAX_PASSWORD: usize = 256;

/// The longest name a keyring's service and its entry may have in a file.
const MAX_SERVICE: usize = 32;
const MAX_ENTRY: usize = 2048;

/// What a new file costs to open: 64 MiB, three passes, one lane. About a
/// tenth of a second here and a second in a browser, which has it to do in
/// JavaScript.
pub const COST: Cost = Cost {
    m: 64 * 1024,
    t: 3,
    p: 1,
};

/// How much work Argon2id is (`m` in KiB).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cost {
    pub m: u32,
    pub t: u32,
    pub p: u32,
}

impl Cost {
    /// A file from anywhere may not take this machine's memory or its
    /// minutes, and none this weak was ever written.
    fn allowed(self) -> bool {
        (19 * 1024..=256 * 1024).contains(&self.m)
            && (2..=10).contains(&self.t)
            && (1..=4).contains(&self.p)
    }
}

/// Why a file, or a password for one, is not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    /// No identity file at all.
    NotFile,
    /// One, and what it holds is not whole, or not what a file may say.
    Damaged,
    /// Of a version this client does not know.
    Newer,
    /// The password does not open it (or it was changed: the two cannot be
    /// told apart).
    Password,
    /// Sealed with a system's keyring: opened only where it was made.
    Keyring,
    TooShort,
    TooLong,
    /// Not enough memory for what the file asks.
    Memory,
    /// The system has no random numbers.
    Random,
}

impl Problem {
    /// The words for it: a key of `client/src/locales`, which every client
    /// reads.
    pub fn words(self) -> &'static str {
        match self {
            Problem::NotFile => "core.identity.notFile",
            Problem::Damaged | Problem::Random => "core.identity.damaged",
            Problem::Newer => "core.identity.newer",
            Problem::Password => "core.identity.wrongPassword",
            Problem::Keyring => "core.identity.elsewhere",
            Problem::TooShort => "core.identity.passwordShort",
            Problem::TooLong => "core.identity.passwordLong",
            Problem::Memory => "core.identity.memory",
        }
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Problem::NotFile => "not an identity file",
            Problem::Damaged => "the identity file is damaged",
            Problem::Newer => "an identity file of a later version",
            Problem::Password => "the password does not open the identity file",
            Problem::Keyring => "the identity file is sealed with a keyring",
            Problem::TooShort => "the password is too short",
            Problem::TooLong => "the password is too long",
            Problem::Memory => "not enough memory to open the identity file",
            Problem::Random => "the operating system has no random numbers",
        })
    }
}

impl std::error::Error for Problem {}

/// What a file holds, as far as it reads without a key.
#[derive(Debug, Clone)]
pub enum IdentityFile {
    /// Version 1: the identity.
    Open(Identity),
    /// Version 2: an identity in a box.
    Locked(Locked),
}

/// An identity in a box.
#[derive(Debug, Clone)]
pub struct Locked {
    head: Head,
    nonce: [u8; 24],
    boxed: [u8; 48],
}

/// All of a file but its box: whoever changes any of it, the box does not
/// open.
#[derive(Debug, Clone)]
struct Head {
    kdf: Kdf,
    /// Whose it is, where the file says so: 64 hex digits, or empty.
    public: String,
    /// As the file has it: what is shown is cleaned.
    name: String,
}

#[derive(Debug, Clone)]
enum Kdf {
    Password { cost: Cost, salt: [u8; 16] },
    Keyring { service: String, entry: String },
}

impl Head {
    /// What the box is bound to: one line for each field, in this order,
    /// the name last. Nothing before the name can hold a line's end, so two
    /// heads never give the same bytes.
    fn bytes(&self) -> Vec<u8> {
        let kdf = match &self.kdf {
            Kdf::Password { cost, salt } => {
                let salt = hex::encode(salt);
                format!("argon2id\n{}\n{}\n{}\n{salt}", cost.m, cost.t, cost.p)
            }
            Kdf::Keyring { service, entry } => format!("keyring\n{service}\n{entry}"),
        };
        format!("{TYPE}-v2\n{kdf}\n{}\n{}", self.public, self.name).into_bytes()
    }
}

#[derive(Serialize, Deserialize)]
struct V1 {
    #[serde(rename = "type")]
    kind: String,
    v: u32,
    secret: String,
    #[serde(default)]
    name: String,
}

#[derive(Serialize, Deserialize)]
struct V2 {
    #[serde(rename = "type")]
    kind: String,
    v: u32,
    #[serde(default)]
    name: String,
    #[serde(default, rename = "pub", skip_serializing_if = "String::is_empty")]
    public: String,
    kdf: V2Kdf,
    nonce: String,
    #[serde(rename = "box")]
    boxed: String,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "alg")]
enum V2Kdf {
    #[serde(rename = "argon2id")]
    Password {
        m: u32,
        t: u32,
        p: u32,
        salt: String,
    },
    #[serde(rename = "keyring")]
    Keyring { service: String, entry: String },
}

/// Exactly `N` bytes in lowercase hex.
fn unhex<const N: usize>(text: &str) -> Option<[u8; N]> {
    if !schatter_proto::is_hex(text, 2 * N) {
        return None;
    }
    let mut out = [0u8; N];
    hex::decode_to_slice(text, &mut out).ok()?;
    Some(out)
}

impl IdentityFile {
    /// Reads a file's text. Nothing is worked out yet: whatever it says,
    /// this is quick.
    pub fn read(text: &str) -> Result<Self, Problem> {
        #[derive(Deserialize)]
        struct Kind {
            #[serde(rename = "type")]
            kind: String,
            v: u64,
        }
        if text.len() > MAX_FILE_LEN {
            return Err(Problem::NotFile);
        }
        let kind: Kind = serde_json::from_str(text).map_err(|_| Problem::NotFile)?;
        if kind.kind != TYPE {
            return Err(Problem::NotFile);
        }
        match kind.v {
            1 => {
                let mut file: V1 = serde_json::from_str(text).map_err(|_| Problem::NotFile)?;
                let identity = Identity::from_secret_hex(&file.secret, &clean_name(&file.name));
                file.secret.zeroize();
                identity.map(Self::Open).map_err(|_| Problem::Damaged)
            }
            2 => {
                let file: V2 = serde_json::from_str(text).map_err(|_| Problem::Damaged)?;
                Self::locked(file).ok_or(Problem::Damaged)
            }
            0 => Err(Problem::NotFile),
            _ => Err(Problem::Newer),
        }
    }

    fn locked(file: V2) -> Option<Self> {
        let kdf = match file.kdf {
            V2Kdf::Password { m, t, p, salt } => Kdf::Password {
                cost: Some(Cost { m, t, p }).filter(|c| c.allowed())?,
                salt: unhex(&salt)?,
            },
            V2Kdf::Keyring { service, entry } => {
                let plain = |s: &str, max: usize| {
                    (1..=max).contains(&s.len())
                        && s.bytes()
                            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                };
                if !plain(&service, MAX_SERVICE) || !plain(&entry, MAX_ENTRY) {
                    return None;
                }
                Kdf::Keyring { service, entry }
            }
        };
        if !file.public.is_empty() && !schatter_proto::is_hex(&file.public, 64) {
            return None;
        }
        Some(Self::Locked(Locked {
            head: Head {
                kdf,
                public: file.public,
                name: file.name,
            },
            nonce: unhex(&file.nonce)?,
            boxed: unhex(&file.boxed)?,
        }))
    }
}

/// Whether `text` says it is an identity file, of whatever version, or
/// holds a secret by the names such files use: one is never sent anywhere.
pub fn looks_like_identity(text: &str) -> bool {
    let Ok(serde_json::Value::Object(o)) = serde_json::from_str::<serde_json::Value>(text) else {
        return false;
    };
    o.get("type").and_then(|v| v.as_str()) == Some(TYPE)
        || o.contains_key("secret")
        || o.contains_key("secretKey")
}

/// The bytes of a password that the key is made from: NFKC, so that a
/// letter typed on one keyboard as one character and on another as two is
/// the same letter. `None` for one longer than any that locks a file.
fn normal(password: &str) -> Option<Zeroizing<String>> {
    // Before any work is done on it: no character takes more than 4 bytes,
    // and normalizing makes 256 of them out of at most as many times 18.
    if password.len() > MAX_PASSWORD * 4 * 18 {
        return None;
    }
    // Reserved whole: a text that grows leaves copies of itself behind.
    let bytes = password.nfkc().map(char::len_utf8).sum();
    let mut out = Zeroizing::new(String::with_capacity(bytes));
    out.extend(password.nfkc());
    (out.chars().count() <= MAX_PASSWORD).then_some(out)
}

/// Whether a password may lock a new file.
pub fn password_ok(password: &str) -> Result<(), Problem> {
    let normal = normal(password).ok_or(Problem::TooLong)?;
    if normal.chars().count() < MIN_PASSWORD {
        return Err(Problem::TooShort);
    }
    Ok(())
}

/// Whether two passwords are the same as far as a file can tell: the same
/// letters, however they were typed.
pub fn same_password(one: &str, two: &str) -> bool {
    matches!((normal(one), normal(two)), (Some(one), Some(two)) if *one == *two)
}

fn derive(password: &str, cost: Cost, salt: &[u8; 16]) -> Result<Zeroizing<[u8; 32]>, Problem> {
    /// One at a time in a program: whoever opens a file, leaves it and
    /// opens the next has all of them worked out, and not all of their
    /// memory at once.
    static AT_WORK: Mutex<()> = Mutex::new(());
    let params = Params::new(cost.m, cost.t, cost.p, Some(32)).map_err(|_| Problem::Damaged)?;
    let _alone = AT_WORK.lock().unwrap_or_else(|e| e.into_inner());
    // Asked for first, since a `Vec` that is given none ends the program.
    // That is all it is good for: Linux and Android give what they do not
    // have, and end a program once it is used. What keeps a file from doing
    // that is the end of its cost.
    let mut memory: Vec<Block> = Vec::new();
    memory
        .try_reserve_exact(params.block_count())
        .map_err(|_| Problem::Memory)?;
    memory.resize(params.block_count(), Block::new());
    let mut key = Zeroizing::new([0u8; 32]);
    let done = Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into_with_memory(password.as_bytes(), salt, key.as_mut(), &mut memory[..]);
    // What the key was made of lies in there.
    memory.iter_mut().for_each(Zeroize::zeroize);
    done.map_err(|_| Problem::Damaged)?;
    Ok(key)
}

impl Locked {
    /// Whose the file says it is.
    pub fn id(&self) -> Option<&str> {
        Some(self.head.public.as_str()).filter(|id| !id.is_empty())
    }

    /// The name the file says, as [`Identity::import`] would take it.
    pub fn name(&self) -> String {
        clean_name(&self.head.name)
    }

    /// The service and the entry of the keyring that keeps the key, where a
    /// keyring does.
    pub fn keyring(&self) -> Option<(&str, &str)> {
        match &self.head.kdf {
            Kdf::Keyring { service, entry } => Some((service, entry)),
            Kdf::Password { .. } => None,
        }
    }

    /// Opens the box with a password. Takes as long as the file costs, up
    /// to some seconds: not on a thread that draws.
    pub fn open(&self, password: &str) -> Result<Identity, Problem> {
        let Kdf::Password { cost, salt } = &self.head.kdf else {
            return Err(Problem::Keyring);
        };
        // One that long locked no file.
        let password = normal(password).ok_or(Problem::Password)?;
        self.open_with(&*derive(&password, *cost, salt)?)
    }

    /// Opens the box with its key.
    pub fn open_with(&self, key: &[u8; 32]) -> Result<Identity, Problem> {
        let secret = XChaCha20Poly1305::new(&Key::from(*key))
            .decrypt(
                &XNonce::from(self.nonce),
                Payload {
                    msg: &self.boxed,
                    aad: &self.head.bytes(),
                },
            )
            .map(Zeroizing::new)
            .map_err(|_| Problem::Password)?;
        let mut seed = [0u8; 32];
        if secret.len() != seed.len() {
            return Err(Problem::Damaged);
        }
        seed.copy_from_slice(&secret);
        let identity = Identity::from_secret(seed, &self.name());
        seed.zeroize();
        // Whoever made it said it is someone's it is not.
        if self.id().is_some_and(|id| id != identity.id()) {
            return Err(Problem::Damaged);
        }
        Ok(identity)
    }
}

impl Identity {
    /// The identity as a file that `password` opens, in every client. Takes
    /// as long as opening it.
    pub fn export_locked(&self, password: &str) -> Result<String, Problem> {
        password_ok(password)?;
        let salt = random_bytes().map_err(|_| Problem::Random)?;
        let nonce = random_bytes().map_err(|_| Problem::Random)?;
        self.locked_with(password, COST, salt, nonce)
    }

    /// [`Self::export_locked`] with everything given: for the test vectors
    /// every client is held to. A salt or a nonce used twice is no secret
    /// kept.
    #[doc(hidden)]
    pub fn locked_with(
        &self,
        password: &str,
        cost: Cost,
        salt: [u8; 16],
        nonce: [u8; 24],
    ) -> Result<String, Problem> {
        let password = normal(password).ok_or(Problem::TooLong)?;
        let key = derive(&password, cost, &salt)?;
        self.boxed(Kdf::Password { cost, salt }, nonce, &key)
    }

    /// The identity as this machine keeps it: in a box whose key the
    /// `service` of a keyring keeps as `entry` (each of small letters,
    /// digits and `-`).
    pub fn sealed(&self, service: &str, entry: &str, key: &[u8; 32]) -> Result<String, Problem> {
        let nonce = random_bytes().map_err(|_| Problem::Random)?;
        let kdf = Kdf::Keyring {
            service: service.to_owned(),
            entry: entry.to_owned(),
        };
        self.boxed(kdf, nonce, key)
    }

    fn boxed(&self, kdf: Kdf, nonce: [u8; 24], key: &[u8; 32]) -> Result<String, Problem> {
        let head = Head {
            kdf,
            public: self.id().to_owned(),
            name: self.name.clone(),
        };
        let boxed = XChaCha20Poly1305::new(&Key::from(*key))
            .encrypt(
                &XNonce::from(nonce),
                Payload {
                    msg: self.seed().as_slice(),
                    aad: &head.bytes(),
                },
            )
            .map_err(|_| Problem::Damaged)?;
        let file = V2 {
            kind: TYPE.into(),
            v: 2,
            name: head.name,
            public: head.public,
            kdf: match head.kdf {
                Kdf::Password { cost, salt } => V2Kdf::Password {
                    m: cost.m,
                    t: cost.t,
                    p: cost.p,
                    salt: hex::encode(salt),
                },
                Kdf::Keyring { service, entry } => V2Kdf::Keyring { service, entry },
            },
            nonce: hex::encode(nonce),
            boxed: hex::encode(boxed),
        };
        serde_json::to_string_pretty(&file).map_err(|_| Problem::Damaged)
    }

    /// The identity as a file anyone who has it can use: version 1.
    pub fn export(&self) -> String {
        let mut file = V1 {
            kind: TYPE.into(),
            v: 1,
            secret: self.secret_hex(),
            name: self.name.clone(),
        };
        // A struct of strings and a number always serializes.
        let text = serde_json::to_string_pretty(&file).unwrap_or_default();
        file.secret.zeroize();
        text
    }

    /// The identity of a file that needs no key: version 1.
    pub fn import(text: &str) -> crate::error::Result<Self> {
        match IdentityFile::read(text) {
            Ok(IdentityFile::Open(identity)) => Ok(identity),
            Ok(IdentityFile::Locked(_)) => Err(crate::error::Error::Identity(Problem::Password)),
            Err(why) => Err(crate::error::Error::Identity(why)),
        }
    }
}
