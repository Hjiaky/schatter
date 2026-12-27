//! Conversations sealed between their two people, so that the server that
//! keeps and passes on their messages cannot read them. What it is for,
//! what it does and what it does not: `docs/design/dm-encryption.md`.
//!
//! A [`crate::Session`] does all of it: what is written into a conversation
//! goes out sealed as soon as the other person is known to have a client
//! that opens it, and what comes in sealed is opened before it is passed on
//! ([`Seal`] says how it came). A program keeps [`Pins`] between its runs.
//! They are what keeps a server from talking a client into the clear again.
//!
//! No cryptography is made here: X25519, HKDF-SHA256 and XChaCha20-Poly1305
//! are the crates'. `core/tests/dm-vectors.json` holds this and the web
//! client to the same bytes.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use ed25519_dalek::VerifyingKey;
use hkdf::Hkdf;
use schatter_proto as proto;
use serde::Serialize;
use serde_json::{Map, Value};
use sha2::Sha256;
use zeroize::Zeroizing;

use crate::ephemeral::{self, File};
use crate::error::{Error, Result};
use crate::identity::{Identity, random_bytes};
use crate::verify;
use crate::wire::{Dm, DmKey, Edit, Ephemeral, Member, Message, Ready, Request};

/// How a message came.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Seal {
    /// In the clear: the server could read it.
    #[default]
    Plain,
    /// Sealed, and opened here: its text and `meta` are what was inside.
    Open,
    /// Sealed, and not to be opened here. Its text is empty: what came
    /// instead of one is not for anyone to read.
    Shut,
}

impl Seal {
    pub fn is_plain(&self) -> bool {
        *self == Seal::Plain
    }
}

/// An edit that came sealed, opened: for whoever knows that `author` wrote
/// the message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opened {
    pub author: String,
    pub content: String,
    pub meta: Option<String>,
}

/// What a seal is for. It is bound to it, so that nothing sealed as one
/// opens as another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    Message,
    Edit,
    Ephemeral,
    /// A file of an ephemeral message, by its place in the list.
    File(usize),
}

impl Purpose {
    fn bound(self, server: &str, channel: &str, author: &str, id: &str) -> String {
        let to = format!("{server}\n{channel}\n{author}\n{id}");
        match self {
            Purpose::Message => format!("schatter-dm-msg-v1\n{to}"),
            Purpose::Edit => format!("schatter-dm-edit-v1\n{to}"),
            Purpose::Ephemeral => format!("schatter-dm-eph-v1\n{to}"),
            Purpose::File(at) => format!("schatter-dm-file-v1\n{to}\n{at}"),
        }
    }
}

const NONCE: usize = 24;
/// A file is filled up to a multiple of this before it is sealed.
const FILE_STEP: usize = 16 * 1024;

/// The bytes a file of `size` takes once it is sealed.
pub fn sealed_file_len(size: u64) -> u64 {
    let step = FILE_STEP as u64;
    size.div_ceil(step)
        .saturating_mul(step)
        .saturating_add(proto::SEAL_LEN as u64)
}

/// What two people seal with: one key for each pair on each server.
pub struct Conversation {
    key: Zeroizing<[u8; 32]>,
    server: String,
    channel: String,
}

impl fmt::Debug for Conversation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Conversation")
            .field("channel", &self.channel)
            .finish_non_exhaustive()
    }
}

impl Conversation {
    /// The conversation of `me` with `peer`. `None` where the two have no
    /// secret: `peer` is no key, or one of small order, with which everyone
    /// comes to the same.
    pub fn new(me: &Identity, server: &str, peer: &str) -> Option<Self> {
        if !proto::is_hex(peer, 64) || !proto::one_line(server) || peer == me.id() {
            return None;
        }
        let mut id = [0u8; 32];
        hex::decode_to_slice(peer, &mut id).ok()?;
        // In the one spelling a point has, as a signature's key is held to.
        let theirs = VerifyingKey::from_bytes(&id)
            .ok()
            .filter(|k| !k.is_weak() && k.to_edwards().compress().to_bytes() == id)?;
        let shared = x25519_dalek::StaticSecret::from(*me.scalar()).diffie_hellman(
            &x25519_dalek::PublicKey::from(theirs.to_montgomery().to_bytes()),
        );
        if !shared.was_contributory() {
            return None;
        }
        let channel = proto::dm_channel_id(server, me.id(), peer);
        let (low, high) = if me.id() <= peer {
            (me.id(), peer)
        } else {
            (peer, me.id())
        };
        let info = format!("schatter-dm-key-v1\n{server}\n{channel}\n{low}\n{high}");
        let mut key = Zeroizing::new([0u8; 32]);
        Hkdf::<Sha256>::new(Some(b"schatter-dm-v1"), shared.as_bytes())
            .expand(info.as_bytes(), key.as_mut_slice())
            .ok()?;
        Some(Self {
            key,
            server: server.to_owned(),
            channel,
        })
    }

    /// The channel it is.
    pub fn channel(&self) -> &str {
        &self.channel
    }

    fn put(
        &self,
        what: Purpose,
        author: &str,
        id: &str,
        plain: &[u8],
        nonce: [u8; NONCE],
    ) -> Option<Vec<u8>> {
        let aad = what.bound(&self.server, &self.channel, author, id);
        let sealed = XChaCha20Poly1305::new(&Key::from(*self.key))
            .encrypt(
                &XNonce::from(nonce),
                Payload {
                    msg: plain,
                    aad: aad.as_bytes(),
                },
            )
            .ok()?;
        let mut out = nonce.to_vec();
        out.extend_from_slice(&sealed);
        Some(out)
    }

    fn take(
        &self,
        what: Purpose,
        author: &str,
        id: &str,
        sealed: &[u8],
    ) -> Option<Zeroizing<Vec<u8>>> {
        let (nonce, sealed) = sealed.split_first_chunk::<NONCE>()?;
        let aad = what.bound(&self.server, &self.channel, author, id);
        XChaCha20Poly1305::new(&Key::from(*self.key))
            .decrypt(
                &XNonce::from(*nonce),
                Payload {
                    msg: sealed,
                    aad: aad.as_bytes(),
                },
            )
            .ok()
            .map(Zeroizing::new)
    }

    /// A text of `author`, one of the two, with the part of its `meta` that
    /// is nobody else's, sealed under a nonce of the caller's. For anything
    /// but a test the nonce is chance: [`Conversation::seal`]. `None` for
    /// more than fits.
    pub fn seal_with(
        &self,
        what: Purpose,
        author: &str,
        id: &str,
        meta: &str,
        text: &str,
        nonce: [u8; NONCE],
    ) -> Option<String> {
        if !proto::one_line(meta) {
            return None;
        }
        if text.chars().count() > MAX_CHARS {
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
        self.put(what, author, id, &plain, nonce)
            .map(|sealed| STANDARD.encode(sealed))
    }

    pub fn seal(
        &self,
        what: Purpose,
        author: &str,
        id: &str,
        meta: &str,
        text: &str,
    ) -> Result<String> {
        self.seal_with(what, author, id, meta, text, random_bytes()?)
            .ok_or(Error::Invalid("more than a message holds"))
    }

    /// The `meta` and the text inside, or `None` for whatever is not a text
    /// that `author` sealed as this, under this id. What is inside is held
    /// to what a server holds a sender to: nobody else could.
    pub fn open(
        &self,
        what: Purpose,
        author: &str,
        id: &str,
        content: &str,
    ) -> Option<(String, String)> {
        if content.len() > proto::MAX_SEALED_LEN {
            return None;
        }
        let sealed = STANDARD.decode(content).ok()?;
        if !proto::sealed_len_ok(sealed.len()) {
            return None;
        }
        let plain = self.take(what, author, id, &sealed)?;
        let (len, rest) = plain.split_first_chunk::<2>()?;
        let (inside, padding) = rest.split_at_checked(usize::from(u16::from_be_bytes(*len)))?;
        if padding.iter().any(|b| *b != 0) {
            return None;
        }
        let (meta, text) = std::str::from_utf8(inside).ok()?.split_once('\n')?;
        (proto::one_line(meta)
            && meta.len() <= MAX_INNER_META
            && !text.contains('\0')
            && text.chars().count() <= MAX_CHARS)
            .then(|| (meta.to_owned(), text.to_owned()))
    }

    /// A file of an ephemeral message, as it goes out.
    pub fn seal_file_with(
        &self,
        author: &str,
        id: &str,
        at: usize,
        data: &[u8],
        nonce: [u8; NONCE],
    ) -> Option<Vec<u8>> {
        let mut plain = Vec::with_capacity(data.len().div_ceil(FILE_STEP) * FILE_STEP);
        plain.extend_from_slice(data);
        plain.resize(plain.capacity(), 0);
        self.put(Purpose::File(at), author, id, &plain, nonce)
    }

    /// The file of `size` bytes inside.
    pub fn open_file(
        &self,
        author: &str,
        id: &str,
        at: usize,
        size: u64,
        sealed: &[u8],
    ) -> Option<Vec<u8>> {
        if sealed_file_len(size) != sealed.len() as u64 {
            return None;
        }
        let mut plain = self.take(Purpose::File(at), author, id, sealed)?;
        let (_, padding) = plain.split_at_checked(usize::try_from(size).ok()?)?;
        if padding.iter().any(|b| *b != 0) {
            return None;
        }
        plain.truncate(usize::try_from(size).ok()?);
        Some(std::mem::take(&mut *plain))
    }
}

/// Characters of a text, as a server allows in the clear
/// (`MAX_CONTENT_LEN` there): of a sealed one it cannot count them.
pub const MAX_CHARS: usize = 4000;

/// Whether `text` says nothing: white space alone, by what either client
/// takes for it (U+FEFF is none in Rust, U+0085 none in JavaScript).
fn blank(text: &str) -> bool {
    text.chars().all(|c| c.is_whitespace() || c == '\u{feff}')
}

/// A whole number, however it is written: JavaScript does not tell `1.0`
/// from `1`.
pub(crate) fn whole(v: &Value) -> Option<u64> {
    const MOST: f64 = 9_007_199_254_740_991.0;
    v.as_u64().or_else(|| {
        let f = v.as_f64()?;
        (f.fract() == 0.0 && (0.0..=MOST).contains(&f)).then_some(f as u64)
    })
}

/// Bytes of the `meta` inside, as a server allows outside.
const MAX_INNER_META: usize = 4096;
/// What of a message's `meta` is content and goes inside: the commands of a
/// bot, the invitation to a game.
const INNER: [&str; 2] = ["cmds", "game"];

fn object(meta: &str) -> Option<Map<String, Value>> {
    match serde_json::from_str(meta) {
        Ok(Value::Object(map)) => Some(map),
        _ => None,
    }
}

/// Whether what carries this `meta` came sealed, in whatever form. One that
/// does not read and has `enc` in it somewhere counts as sealed too: what it
/// carries is not for anyone to read as a text.
pub fn is_sealed(meta: Option<&str>) -> bool {
    // A key can be written with escapes, too.
    meta.filter(|m| m.contains("enc") || m.contains('\\'))
        .is_some_and(|m| match object(m) {
            Some(map) => map.contains_key("enc"),
            None => unescaped(m).contains("enc"),
        })
}

/// `text` with every `\uXXXX` as what it stands for.
fn unescaped(text: &str) -> String {
    let mut parts = text.split("\\u");
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let digits = part
            .get(..4)
            .filter(|d| d.bytes().all(|b| b.is_ascii_hexdigit()));
        match digits.and_then(|d| u32::from_str_radix(d, 16).ok()) {
            Some(code) => {
                out.push(char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER));
                out.push_str(&part[4..]);
            }
            None => {
                out.push_str("\\u");
                out.push_str(part);
            }
        }
    }
    out
}

/// The `re` of a `meta`, for one that is not to be opened.
fn answers(map: &Map<String, Value>) -> Option<(String, Value)> {
    map.get("re")
        .filter(|re| re.is_string())
        .map(|re| ("re".to_owned(), re.clone()))
}

fn meta_of(map: Map<String, Value>) -> Option<String> {
    (!map.is_empty()).then(|| Value::Object(map).to_string())
}

/// A `meta` in two: what the server sees of it, and what goes inside. Whom
/// it mentions is left out: a conversation has one other person.
fn split(meta: Option<&str>) -> Result<(String, String)> {
    let mut map = match meta {
        None => Map::new(),
        Some(meta) => object(meta).ok_or(Error::Invalid("the meta of a message"))?,
    };
    if map.contains_key("files") {
        return Err(Error::Invalid("a file in a conversation"));
    }
    let mut outer: Map<String, Value> = answers(&map).into_iter().collect();
    outer.insert("enc".into(), proto::DM_ENC.into());
    let inner: Map<String, Value> = INNER
        .iter()
        .filter_map(|key| map.remove_entry(*key))
        .collect();
    Ok((
        Value::Object(outer).to_string(),
        meta_of(inner).unwrap_or_default(),
    ))
}

/// The two put together again, as a message that was never sealed has them.
fn join(outer: Option<&str>, inner: &str) -> Option<Option<String>> {
    let outer = object(outer?)?;
    if outer.get("enc").and_then(whole) != Some(proto::DM_ENC.into()) {
        return None;
    }
    let mut map: Map<String, Value> = if inner.is_empty() {
        Map::new()
    } else {
        let mut inner = object(inner)?;
        INNER
            .iter()
            .filter_map(|key| inner.remove_entry(*key))
            .collect()
    };
    map.extend(answers(&outer));
    Some(meta_of(map))
}

// ------------------------------------------------------------------ files

/// What goes over the wire of a sealed file: its size and its SHA-256.
type Wire = (u64, [u8; 32]);

/// The files of an ephemeral message as they go out: as they are, or sealed
/// where the message is ([`crate::Handle::pack`]).
#[derive(Debug, Clone, Default)]
pub struct Packed {
    pub(crate) listed: Vec<File>,
    /// The message they were sealed for, and what the server is told of
    /// them; `None` where they go as they are.
    pub(crate) sealed: Option<(String, Vec<Wire>)>,
    data: Vec<Arc<Vec<u8>>>,
}

impl Packed {
    /// As they are.
    pub(crate) fn plain(listed: Vec<File>, data: Vec<Arc<Vec<u8>>>) -> Self {
        Self {
            listed,
            sealed: None,
            data,
        }
    }

    /// The bytes that go out, file by file: a program sends them in pieces
    /// ([`crate::Handle::eph_piece`]).
    pub fn data(&self) -> &[Arc<Vec<u8>>] {
        &self.data
    }

    /// All of them together: what a server's limit counts.
    pub fn len(&self) -> u64 {
        self.data
            .iter()
            .fold(0, |n, d| n.saturating_add(d.len() as u64))
    }

    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }
}

/// `{"enc":1,"files":[{"h":…,"s":…}]}`: all a server needs of sealed files.
fn outer_files(files: &[Wire]) -> String {
    let mut meta = Map::new();
    meta.insert("enc".into(), proto::DM_ENC.into());
    if !files.is_empty() {
        let list = files
            .iter()
            .map(|(s, h)| serde_json::json!({ "s": s, "h": hex::encode(h) }));
        meta.insert("files".into(), Value::Array(list.collect()));
    }
    Value::Object(meta).to_string()
}

fn read_outer_files(meta: &str) -> Option<Vec<Wire>> {
    let map = object(meta)?;
    if map.get("enc").and_then(whole) != Some(proto::DM_ENC.into())
        || map.keys().any(|k| k != "enc" && k != "files")
    {
        return None;
    }
    let list = match map.get("files") {
        None => return Some(Vec::new()),
        Some(Value::Array(list)) if (1..=ephemeral::MAX_FILES).contains(&list.len()) => list,
        Some(_) => return None,
    };
    let mut total = 0u64;
    let mut out = Vec::with_capacity(list.len());
    for f in list {
        let size = f.get("s").and_then(whole).filter(|s| *s > 0)?;
        total = total.checked_add(size)?;
        let hash = f.get("h").and_then(Value::as_str)?;
        let mut h = [0u8; 32];
        if !proto::is_hex(hash, 64)
            || hex::decode_to_slice(hash, &mut h).is_err()
            || total > ephemeral::MAX_BYTES
        {
            return None;
        }
        out.push((size, h));
    }
    Some(out)
}

/// What the files of a sealed ephemeral message arrive as, and what opens
/// them. [`ephemeral::Incoming::of`] uses it.
#[derive(Clone)]
pub struct Parts {
    talk: Arc<Conversation>,
    author: String,
    id: String,
    files: Vec<Wire>,
}

impl Parts {
    pub(crate) fn file(&self, at: usize) -> Option<Wire> {
        self.files.get(at).copied()
    }

    pub(crate) fn open(&self, at: usize, size: u64, sealed: &[u8]) -> Option<Vec<u8>> {
        self.talk
            .open_file(&self.author, &self.id, at, size, sealed)
    }
}

impl PartialEq for Parts {
    fn eq(&self, other: &Self) -> bool {
        (&self.author, &self.id, &self.files) == (&other.author, &other.id, &other.files)
    }
}
impl Eq for Parts {}

impl fmt::Debug for Parts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Parts")
            .field("id", &self.id)
            .field("files", &self.files.len())
            .finish_non_exhaustive()
    }
}

// ------------------------------------------------------------- who can read

/// Whom nothing is written to in the clear any more, by server: those a
/// valid statement or a sealed message was once seen of, and which
/// conversations those are. One for a whole program, handed to every session
/// ([`crate::Options::pins`]) and kept between its runs: [`Pins::read`] at
/// the start, [`Pins::on_change`] to write it down. A program that does not
/// keep it starts anew each time, and a server can then begin anew too.
///
/// The person alone is not enough: the id of a conversation is a hash, and a
/// server that leaves the person out and calls it a channel would have it
/// written in like one. By its own id it is known whatever else is said.
///
/// It has an end ([`Pins::MOST`] people a server, [`Pins::MOST_TALKS`]
/// conversations, [`Pins::MOST_SERVERS`] servers), and past the people's and
/// the servers' **everyone** there counts as remembered: a server that names
/// people by the thousand gets nobody forgotten.
///
/// It also knows, for as long as the program runs and not after, whose each
/// conversation is that any session was told of. A program shows them for as
/// long ([`crate::State`]), over a lost connection too, so whoever writes
/// into one must know it for as long.
#[derive(Clone, Default)]
pub struct Pins(Arc<PinsInner>);

type OnChange = Box<dyn Fn(&str) + Send + Sync>;

/// What is remembered of one server, each by the start of its id.
#[derive(Default)]
struct Kept {
    people: BTreeSet<String>,
    talks: BTreeSet<String>,
}

#[derive(Default)]
struct PinsInner {
    by_server: Mutex<BTreeMap<String, Kept>>,
    /// For each identity on each server, the other person of each of its
    /// conversations, by the conversation's id.
    met: Mutex<HashMap<String, HashMap<String, String>>>,
    changed: Mutex<Option<OnChange>>,
    changes: AtomicU64,
}

impl fmt::Debug for Pins {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Pins")
    }
}

/// Digits of an id that are kept. Someone whose id begins like another's is
/// taken for remembered too, which leads to a seal and never to the clear.
const PIN_LEN: usize = 16;

fn locked<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

/// The starts of ids in what [`Pins::text`] runs together.
fn starts(run: &str, most: usize) -> Option<BTreeSet<String>> {
    let (starts, _) = run.as_bytes().as_chunks::<PIN_LEN>();
    proto::is_hex(run, run.len()).then(|| {
        starts
            .iter()
            .take(most)
            .map(|p| String::from_utf8_lossy(p).into_owned())
            .collect()
    })
}

impl Pins {
    pub const MOST: usize = 4096;
    /// More than people: each of a program's identities has a conversation
    /// of its own with someone.
    pub const MOST_TALKS: usize = 4 * Self::MOST;
    pub const MOST_SERVERS: usize = 1024;
    /// Bytes [`Pins::text`] has at most.
    pub const MOST_TEXT: usize =
        Self::MOST_SERVERS * (2 * 67 + PIN_LEN * (Self::MOST + Self::MOST_TALKS));

    pub fn new() -> Self {
        Self::default()
    }

    /// From what [`Pins::text`] wrote: a line for each server, its id and
    /// then those of the people, run together, and after these lines one
    /// more for each with its conversations, which begin with `=`. A line
    /// that is neither is passed over; what an older version wrote has the
    /// first kind alone.
    pub fn read(text: &str) -> Self {
        let mut by_server: BTreeMap<String, Kept> = BTreeMap::new();
        for line in text.lines().take(2 * Self::MOST_SERVERS) {
            let Some((server, run)) = line.split_once(' ') else {
                continue;
            };
            let room = by_server.len() < Self::MOST_SERVERS || by_server.contains_key(server);
            if !room || !proto::is_hex(server, 64) {
                continue;
            }
            let (run, talks) = match run.strip_prefix('=') {
                Some(talks) => (talks, true),
                None => (run, false),
            };
            let most = if talks { Self::MOST_TALKS } else { Self::MOST };
            let Some(starts) = starts(run, most) else {
                continue;
            };
            let kept = by_server.entry(server.to_owned()).or_default();
            if talks {
                kept.talks = starts;
            } else {
                kept.people = starts;
            }
        }
        Self(Arc::new(PinsInner {
            by_server: Mutex::new(by_server),
            ..PinsInner::default()
        }))
    }

    pub fn text(&self) -> String {
        let mut out = String::new();
        let by_server = locked(&self.0.by_server);
        for (server, kept) in &*by_server {
            out.push_str(server);
            out.push(' ');
            kept.people.iter().for_each(|p| out.push_str(p));
            out.push('\n');
        }
        for (server, kept) in by_server.iter().filter(|(_, k)| !k.talks.is_empty()) {
            out.push_str(server);
            out.push_str(" =");
            kept.talks.iter().for_each(|t| out.push_str(t));
            out.push('\n');
        }
        out
    }

    /// `write` is called with the whole text whenever something was added,
    /// on whatever thread that happens.
    pub fn on_change(&self, write: impl Fn(&str) + Send + Sync + 'static) {
        *locked(&self.0.changed) = Some(Box::new(write));
    }

    /// Goes up whenever something was added: what is shown of it
    /// ([`crate::State::seals`]) may be another then.
    pub fn changes(&self) -> u64 {
        self.0.changes.load(Ordering::Relaxed)
    }

    pub fn has(&self, server: &str, peer: &str) -> bool {
        let by_server = locked(&self.0.by_server);
        match by_server.get(server) {
            Some(kept) => {
                kept.people.len() >= Self::MOST
                    || peer.get(..PIN_LEN).is_some_and(|p| kept.people.contains(p))
            }
            None => by_server.len() >= Self::MOST_SERVERS,
        }
    }

    /// Whether `peer` is among those remembered, and does not only count as
    /// if because there are too many.
    fn names(&self, server: &str, peer: &str) -> bool {
        let by_server = locked(&self.0.by_server);
        let kept = by_server.get(server);
        kept.zip(peer.get(..PIN_LEN))
            .is_some_and(|(kept, start)| kept.people.contains(start))
    }

    /// Whether `channel` is a conversation nothing goes into in the clear,
    /// by its id alone.
    pub fn has_talk(&self, server: &str, channel: &str) -> bool {
        let by_server = locked(&self.0.by_server);
        let kept = by_server.get(server);
        kept.zip(channel.get(..PIN_LEN))
            .is_some_and(|(kept, start)| kept.talks.contains(start))
    }

    /// Remembers people, each with the conversation there is with them.
    fn add<'a>(&self, server: &str, pairs: impl IntoIterator<Item = (&'a str, &'a str)>) {
        let mut more = false;
        {
            let mut by_server = locked(&self.0.by_server);
            if by_server.len() >= Self::MOST_SERVERS && !by_server.contains_key(server) {
                return;
            }
            for (peer, channel) in pairs {
                let (Some(peer), Some(talk)) = (peer.get(..PIN_LEN), channel.get(..PIN_LEN)) else {
                    continue;
                };
                let kept = by_server.entry(server.to_owned()).or_default();
                for (kept, most, start) in [
                    (&mut kept.people, Self::MOST, peer),
                    (&mut kept.talks, Self::MOST_TALKS, talk),
                ] {
                    if kept.len() < most && !kept.contains(start) {
                        more |= kept.insert(start.to_owned());
                    }
                }
            }
        }
        if !more {
            return;
        }
        self.0.changes.fetch_add(1, Ordering::Relaxed);
        if let Some(write) = &*locked(&self.0.changed) {
            write(&self.text());
        }
    }

    /// Whose conversation `channel` is, as any session of `whose` was told.
    fn met(&self, whose: &str, channel: &str) -> Option<String> {
        locked(&self.0.met).get(whose)?.get(channel).cloned()
    }

    /// Notes whose it is, for the rest of the run. False if there is no
    /// room for another.
    fn meet(&self, whose: &str, channel: &str, peer: &str) -> bool {
        let mut met = locked(&self.0.met);
        let met = match met.get_mut(whose) {
            Some(met) => met,
            None => met.entry(whose.to_owned()).or_default(),
        };
        if !met.contains_key(channel) {
            if met.len() >= MAX_TALKS {
                return false;
            }
            met.insert(channel.to_owned(), peer.to_owned());
        }
        true
    }
}

/// Conversations known of one server, as many as a [`crate::State`] keeps.
/// Another is not passed on: what is written into a channel that is not
/// known to be a conversation goes out as it is.
const MAX_TALKS: usize = crate::state::MAX_DMS;
/// Keys held at once. Made again when it is needed again.
const MAX_KEYS: usize = 64;
/// Statements checked for one `ready`, a signature each; the others when
/// their conversation is looked at.
const MAX_CHECKED: usize = 1000;
/// People whose statements are held, as many as a [`crate::State`] keeps.
const MAX_SAID: usize = crate::state::MAX_MEMBERS;

/// A statement, in as few bytes as it takes: there is one for every member.
struct Said {
    enc: u32,
    ts: i64,
    sig: [u8; 64],
}

#[derive(Default)]
struct Known {
    said: HashMap<String, Said>,
    keys: HashMap<String, Option<Arc<Conversation>>>,
}

/// What one session knows of its conversations, and what seals and opens
/// them.
pub(crate) struct Vault {
    me: Identity,
    server: String,
    /// This identity on this server, for [`Pins::met`].
    whose: String,
    pins: Pins,
    known: Mutex<Known>,
    /// The time to state again under, if the first statement is refused.
    again: Mutex<Option<i64>>,
}

impl fmt::Debug for Vault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Vault")
    }
}

impl Vault {
    pub fn new(me: &Identity, server: &str, pins: Pins) -> Self {
        Self {
            me: me.clone(),
            server: server.to_owned(),
            whose: format!("{server} {}", me.id()),
            pins,
            known: Mutex::default(),
            again: Mutex::default(),
        }
    }

    /// The id of the conversation with `peer`.
    fn talk_id(&self, peer: &str) -> String {
        proto::dm_channel_id(&self.server, self.me.id(), peer)
    }

    /// Notes a conversation under the id its two people give it. Says
    /// whether it is one, and is known now.
    fn note(&self, channel: &str, peer: &str) -> bool {
        peer != self.me.id()
            && self.talk_id(peer) == channel
            && self.pins.meet(&self.whose, channel, peer)
    }

    /// The other person of the conversation `channel`, `None` for a
    /// channel. **An error where that is in doubt**: what is remembered as a
    /// conversation is one, though nobody has said with whom, and nothing
    /// may take it for a channel. All that goes out, all that is shown of it
    /// and all that comes as a channel asks here.
    fn peer_of(&self, channel: &str) -> Result<Option<String>> {
        match self.pins.met(&self.whose, channel) {
            Some(peer) => Ok(Some(peer)),
            None if self.pins.has_talk(&self.server, channel) => Err(Error::InDoubt),
            None => Ok(None),
        }
    }

    /// Whether what a server calls a channel is one. A conversation comes as
    /// that, under the id its two people give it, and in no other way.
    pub fn is_channel(&self, id: &str) -> bool {
        matches!(self.peer_of(id), Ok(None))
    }

    /// A `ready`: who said what, and which conversations there are. One
    /// that is not taken is taken out of it, and so is a channel that is a
    /// conversation.
    pub fn ready(&self, ready: &mut Ready) {
        let mut known = locked(&self.known);
        known.said.clear();
        for m in &ready.members {
            Self::said(&mut known, m);
        }
        ready.dms.retain(|dm| self.note(&dm.channel, &dm.peer));
        let mut able: Vec<(&str, String)> = Vec::new();
        for dm in ready.dms.iter().take(MAX_CHECKED) {
            if !self.pins.has(&self.server, &dm.peer) && self.stated(&mut known, &dm.peer) {
                able.push((&dm.peer, dm.channel.clone()));
            }
        }
        // Whoever is remembered without their conversation, as an older
        // version kept them, is so with it from here on.
        let people = ready.members.iter().map(|m| &m.id);
        for peer in people.chain(ready.dms.iter().map(|dm| &dm.peer)) {
            if self.pins.names(&self.server, peer) {
                able.push((peer, self.talk_id(peer)));
            }
        }
        let pairs = able.iter().map(|(peer, talk)| (*peer, talk.as_str()));
        self.pins.add(&self.server, pairs);
        ready.channels.retain(|c| self.is_channel(&c.id));
    }

    /// Keeps the statement of a member, one for as many as there can be.
    fn said(known: &mut Known, m: &Member) {
        let said = m.dm_key.as_ref().filter(|_| !m.gone).and_then(|k| {
            let mut sig = [0u8; 64];
            hex::decode_to_slice(&k.sig, &mut sig).ok()?;
            Some(Said {
                enc: k.enc,
                ts: k.ts,
                sig,
            })
        });
        let room = known.said.len() < MAX_SAID || known.said.contains_key(&m.id);
        match said {
            Some(said) if room && proto::is_hex(&m.id, 64) => {
                known.said.insert(m.id.clone(), said);
            }
            _ => {
                known.said.remove(&m.id);
            }
        }
    }

    pub fn member(&self, m: &Member) {
        let mut known = locked(&self.known);
        Self::said(&mut known, m);
        let talk = self.talk_id(&m.id);
        if matches!(self.peer_of(&talk), Ok(Some(_))) || self.pins.names(&self.server, &m.id) {
            self.sealed_to(&mut known, &talk, &m.id);
        }
    }

    /// A conversation the server tells of: whether it can be taken.
    pub fn dm(&self, dm: &Dm) -> bool {
        self.note(&dm.channel, &dm.peer)
    }

    /// Someone was heard in `channel`: if that is what the two of us have,
    /// it is noted, though no server told of it, or an answer would go out
    /// as into a channel. False if there is no room to: then what they said
    /// is not to be passed on.
    pub fn heard(&self, channel: &str, author: &str) -> bool {
        author == self.me.id() || self.talk_id(author) != channel || self.note(channel, author)
    }

    /// Whether `peer` stated, under their signature, that they can open
    /// what is sealed. One that does not hold is looked at once.
    fn stated(&self, known: &mut Known, peer: &str) -> bool {
        let Some(said) = known.said.get(peer) else {
            return false;
        };
        let key = DmKey {
            enc: said.enc,
            ts: said.ts,
            sig: hex::encode(said.sig),
        };
        let holds = verify::dm_key(&self.server, peer, &key);
        if !holds {
            known.said.remove(peer);
        }
        holds
    }

    /// Whether what is said to `peer`, in the conversation `channel`, goes
    /// out sealed. From the first time it does, it always will.
    fn sealed_to(&self, known: &mut Known, channel: &str, peer: &str) -> bool {
        let sealed = self.pins.has(&self.server, peer)
            || self.pins.has_talk(&self.server, channel)
            || (self.stated(known, peer) && self.talk(known, peer).is_some());
        if sealed {
            self.pins.add(&self.server, [(peer, channel)]);
        }
        sealed
    }

    fn talk(&self, known: &mut Known, peer: &str) -> Option<Arc<Conversation>> {
        if let Some(talk) = known.keys.get(peer) {
            return talk.clone();
        }
        if known.keys.len() >= MAX_KEYS {
            known.keys.clear();
        }
        let talk = Conversation::new(&self.me, &self.server, peer).map(Arc::new);
        known.keys.insert(peer.to_owned(), talk.clone());
        talk
    }

    /// Whether `channel` is a conversation, and whether what is written
    /// there is sealed; `None` for a channel. By the same answer as what
    /// goes out: where that would be an error nothing goes out in the clear
    /// either, so this says that it is sealed.
    pub fn seals(&self, channel: &str) -> Option<bool> {
        match self.peer_of(channel) {
            Ok(None) => None,
            Ok(Some(peer)) => Some(self.sealed_to(&mut locked(&self.known), channel, &peer)),
            Err(_) => Some(true),
        }
    }

    /// The last look at whatever goes out, by whoever made it: words in the
    /// clear do not go into a conversation that is sealed, nor into one of
    /// which nobody knows whose it is.
    ///
    /// Whoever asks for a conversation knows whose it is from then on, and
    /// need not wait for the server to say so: what is written meanwhile
    /// would go out as into a channel.
    pub fn guard(&self, request: &Request) -> Result<()> {
        if let Request::DmOpen { user } = request {
            // Oneself and what is no id are the server's to refuse.
            let someone = proto::is_hex(user, 64) && user != self.me.id();
            return match !someone || self.note(&self.talk_id(user), user) {
                true => Ok(()),
                false => Err(Error::ManyTalks),
            };
        }
        let (Request::Send { channel, meta, .. }
        | Request::Edit { channel, meta, .. }
        | Request::Eph { channel, meta, .. }) = request
        else {
            return Ok(());
        };
        // Not `is_sealed`: that says what is not to be shown, and takes more
        // for sealed than is.
        let sealed = match request {
            Request::Eph { .. } => meta.as_deref().and_then(read_outer_files).is_some(),
            _ => join(meta.as_deref(), "").is_some(),
        };
        if sealed || self.seals(channel) != Some(true) {
            return Ok(());
        }
        Err(Error::InDoubt)
    }

    /// What goes out of a message, an edit or an ephemeral message instead
    /// of its text and its `meta`; `None` where it goes as it is: into a
    /// channel, or to someone who is not known to be able to open it.
    pub fn seal(
        &self,
        what: Purpose,
        channel: &str,
        id: &str,
        meta: Option<&str>,
        text: &str,
    ) -> Result<Option<(String, String)>> {
        let Some(talk) = self.talk_out(channel)? else {
            return Ok(None);
        };
        let (outer, inner) = split(meta)?;
        let sealed = talk.seal(what, self.me.id(), id, &inner, text)?;
        Ok(Some((outer, sealed)))
    }

    /// What `channel` is to be sealed with. An error where it is to be and
    /// there is no key: nothing is sent then.
    fn talk_out(&self, channel: &str) -> Result<Option<Arc<Conversation>>> {
        let Some(peer) = self.peer_of(channel)? else {
            return Ok(None);
        };
        let mut known = locked(&self.known);
        if !self.sealed_to(&mut known, channel, &peer) {
            return Ok(None);
        }
        self.talk(&mut known, &peer)
            .map(Some)
            .ok_or(Error::Invalid("nothing can be sealed for this person"))
    }

    /// The files of an ephemeral message, made ready to go out.
    pub fn pack(
        &self,
        channel: &str,
        id: &str,
        files: &[File],
        data: Vec<Arc<Vec<u8>>>,
    ) -> Result<Packed> {
        let listed = files.to_vec();
        if files.len() != data.len()
            || files
                .iter()
                .zip(&data)
                .any(|(f, d)| f.size != d.len() as u64)
        {
            return Err(Error::Invalid("the files"));
        }
        let talk = match files.is_empty() {
            true => None,
            false => self.talk_out(channel)?,
        };
        let Some(talk) = talk else {
            return Ok(Packed::plain(listed, data));
        };
        let mut outer = Vec::with_capacity(data.len());
        let mut out = Vec::with_capacity(data.len());
        for (at, file) in data.iter().enumerate() {
            let sealed = talk
                .seal_file_with(self.me.id(), id, at, file, random_bytes()?)
                .ok_or(Error::Invalid("the files"))?;
            outer.push((sealed.len() as u64, ephemeral::hash(&sealed)));
            out.push(Arc::new(sealed));
        }
        Ok(Packed {
            listed,
            sealed: Some((id.to_owned(), outer)),
            data: out,
        })
    }

    /// An ephemeral message as it goes out: its text and its `meta`.
    pub fn seal_ephemeral(
        &self,
        channel: &str,
        id: &str,
        packed: &Packed,
        text: &str,
    ) -> Result<(String, Option<String>)> {
        let listed = (!packed.listed.is_empty()).then(|| ephemeral::meta(&packed.listed));
        // What the server would refuse, and what others would not read.
        if listed.is_some() && ephemeral::files(listed.as_deref()).is_none() {
            return Err(Error::Invalid("the files"));
        }
        let Some(talk) = self.talk_out(channel)? else {
            // Sealed files in a message that is not: nobody could open them.
            return match packed.sealed {
                None => Ok((text.to_owned(), listed)),
                Some(_) => Err(Error::Invalid("the files")),
            };
        };
        let outer = match &packed.sealed {
            Some((of, files)) if of == id && packed.len() <= ephemeral::MAX_BYTES => {
                files.as_slice()
            }
            None if packed.listed.is_empty() => &[],
            // Packed for another message, or before the conversation was
            // sealed: they do not go out as they are.
            _ => return Err(Error::Invalid("the files")),
        };
        let inner = listed.unwrap_or_default();
        let sealed = talk.seal(Purpose::Ephemeral, self.me.id(), id, &inner, text)?;
        Ok((sealed, Some(outer_files(outer))))
    }

    // -------------------------------------------------------------- coming in

    /// The conversation a message of `author` in `channel` belongs to, if
    /// it does to one.
    fn talk_in(
        &self,
        known: &mut Known,
        channel: &str,
        author: &str,
    ) -> Option<(String, Arc<Conversation>)> {
        if author != self.me.id() {
            self.note(channel, author);
        }
        let peer = self.peer_of(channel).ok()??;
        if author != self.me.id() && author != peer {
            return None;
        }
        let talk = self.talk(known, &peer)?;
        Some((peer, talk))
    }

    fn open(
        &self,
        what: Purpose,
        (channel, author, id): (&str, &str, &str),
        content: &str,
        meta: Option<&str>,
        signed: bool,
    ) -> Option<(String, Option<String>)> {
        let mut known = locked(&self.known);
        let (peer, talk) = self.talk_in(&mut known, channel, author)?;
        let (inner, text) = talk.open(what, author, id, content)?;
        let meta = join(meta, &inner)?;
        if blank(&text) {
            return None;
        }
        // Only what one of the two signed is a word of theirs that they can.
        if signed {
            self.pins.add(&self.server, [(peer.as_str(), channel)]);
        }
        Some((text, meta))
    }

    /// Opens a message that came sealed. Its signature has been looked at:
    /// what is signed is what came.
    pub fn open_message(&self, m: &mut Message) {
        if !is_sealed(m.meta.as_deref()) {
            return;
        }
        let what = match m.edit {
            None => Purpose::Message,
            Some(_) => Purpose::Edit,
        };
        let of = (&*m.channel, &*m.author, &*m.id);
        match self.open(what, of, &m.content, m.meta.as_deref(), m.verified) {
            Some((content, meta)) => {
                m.content = content;
                m.meta = meta;
                m.seal = Seal::Open;
            }
            None => shut(m),
        }
    }

    /// Opens an edit that came sealed. Its frame does not say who wrote the
    /// message, so this says as whose it opens: whoever keeps the message
    /// knows whether it is theirs, and checks the signature.
    pub fn open_edit(
        &self,
        channel: &str,
        id: &str,
        content: &str,
        meta: Option<&str>,
        edit: &Edit,
    ) -> Option<Opened> {
        if !is_sealed(meta) {
            return None;
        }
        let peer = self.peer_of(channel).ok()??;
        [self.me.id(), &peer].into_iter().find_map(|author| {
            let signed = verify::edited(&self.server, author, channel, id, content, meta, edit);
            let of = (channel, author, id);
            let (content, meta) = self.open(Purpose::Edit, of, content, meta, signed)?;
            Some(Opened {
                author: author.to_owned(),
                content,
                meta,
            })
        })
    }

    /// Opens an ephemeral message that came sealed, and has been checked.
    pub fn open_ephemeral(&self, e: &mut Ephemeral) {
        if !is_sealed(e.meta.as_deref()) {
            return;
        }
        let opened = (|| {
            let outer = read_outer_files(e.meta.as_deref()?)?;
            let mut known = locked(&self.known);
            let (peer, talk) = self.talk_in(&mut known, &e.channel, &e.author)?;
            let (inner, text) = talk.open(Purpose::Ephemeral, &e.author, &e.id, &e.content)?;
            let inner = (!inner.is_empty()).then_some(inner);
            let files = ephemeral::files(inner.as_deref())?;
            let fit = files.len() == outer.len()
                && files
                    .iter()
                    .zip(&outer)
                    .all(|(f, (size, _))| sealed_file_len(f.size) == *size);
            if !fit || (files.is_empty() && blank(&text)) {
                return None;
            }
            self.pins
                .add(&self.server, [(peer.as_str(), e.channel.as_str())]);
            let parts = (!files.is_empty()).then(|| Parts {
                talk,
                author: e.author.clone(),
                id: e.id.clone(),
                files: outer,
            });
            Some((text, inner, parts))
        })();
        match opened {
            Some((text, inner, parts)) => {
                e.content = text;
                e.meta = inner;
                e.parts = parts;
                e.seal = Seal::Open;
            }
            None => {
                e.content = String::new();
                e.meta = None;
                e.seal = Seal::Shut;
            }
        }
    }

    /// The statement to leave with a server that has none of this identity,
    /// or none that holds.
    pub fn statement(&self, ready: &Ready, now: i64) -> Option<DmKey> {
        let there = ready.me.dm_key.as_ref();
        if there.is_some_and(|k| verify::dm_key(&self.server, self.me.id(), k)) {
            return None;
        }
        *locked(&self.again) = Some(there.map_or(0, |k| k.ts).saturating_add(1));
        Some(self.state(now))
    }

    fn state(&self, ts: i64) -> DmKey {
        let payload = proto::dm_key_payload(&self.server, proto::DM_ENC, ts);
        DmKey {
            enc: proto::DM_ENC,
            ts,
            sig: self.me.sign(&payload),
        }
    }

    /// The statement once more, after the server refused it: with a clock
    /// that is far ahead it is one from the future. Its time only says
    /// which of two is the newer, so any that is later than the last will
    /// do. Without it the other person would read for good that this one
    /// has no client that can. Once a session.
    pub fn statement_again(&self) -> Option<DmKey> {
        locked(&self.again).take().map(|ts| self.state(ts))
    }
}

/// Empties a message that came sealed and is not to be opened: what is
/// left of it is who, when, and what it answers.
pub(crate) fn shut(m: &mut Message) {
    let answered = m.meta.as_deref().and_then(object);
    m.meta = meta_of(answered.iter().filter_map(answers).collect());
    m.content = String::new();
    m.seal = Seal::Shut;
}

/// Which conversations of a server are sealed, for whoever shows them: part
/// of a `ready` that came through a session, and of the [`crate::State`]
/// made from it. It is always as of now.
#[derive(Clone)]
pub struct Seals(pub(crate) Arc<Vault>);

impl Seals {
    /// `None` for a channel; for a conversation, whether what is written
    /// there goes out sealed.
    pub fn of(&self, channel: &str) -> Option<bool> {
        self.0.seals(channel)
    }
}

impl fmt::Debug for Seals {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Seals")
    }
}

/// Two are the same if they are of one session.
impl PartialEq for Seals {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(id: &str, gone: bool) -> Member {
        serde_json::from_value(serde_json::json!({
            "id": id, "name": "x", "role": "member", "gone": gone,
            "dm_key": {"enc": 1, "ts": 1, "sig": "00".repeat(64)},
        }))
        .unwrap()
    }

    /// Statements are held of as many as there can be members: a server can
    /// name new people for as long as it likes.
    #[test]
    fn statements_have_an_end() {
        let mut known = Known::default();
        for id in ["x", "", &"AB".repeat(32), &"ab".repeat(33)] {
            Vault::said(&mut known, &member(id, false));
        }
        assert!(known.said.is_empty(), "no id");
        let id = |n: usize| format!("{n:064x}");
        Vault::said(&mut known, &member(&id(0), false));
        Vault::said(&mut known, &member(&id(0), true));
        assert!(known.said.is_empty(), "gone");
        let mut one = member(&id(0), false);
        for n in 0..MAX_SAID + 100 {
            one.id = id(n);
            Vault::said(&mut known, &one);
        }
        assert_eq!(known.said.len(), MAX_SAID);
        // Whoever has a place keeps it, and can be told of anew.
        one.id = id(3);
        one.dm_key.as_mut().unwrap().ts = 9;
        Vault::said(&mut known, &one);
        assert_eq!(known.said[&id(3)].ts, 9);
    }

    /// What is read of a `meta` and of a text is the same in both clients,
    /// or one shows what the other calls damaged.
    #[test]
    fn it_is_read_as_the_web_client_reads_it() {
        let v: Value = serde_json::from_str(include_str!("../tests/dm-vectors.json")).unwrap();
        let all = |key: &str| v[key].as_array().unwrap().clone();
        for case in all("blank") {
            let is = case["blank"].as_bool().unwrap();
            assert_eq!(blank(case["text"].as_str().unwrap()), is, "{case}");
        }
        for case in all("metas") {
            let outer = case["outer"].as_str();
            let joined = join(outer, case["inner"].as_str().unwrap());
            let value = |meta: &str| serde_json::from_str::<Value>(meta).unwrap();
            let read = joined.map(|meta| value(meta.as_deref().unwrap_or("{}")));
            assert_eq!(read, case["read"].as_str().map(value), "{case}");
        }
        for case in all("sealed") {
            let is = case["sealed"].as_bool().unwrap();
            assert_eq!(is_sealed(case["meta"].as_str()), is, "{case}");
        }
        for case in all("outer_files") {
            let read = read_outer_files(case["meta"].as_str().unwrap());
            assert_eq!(read.is_some(), case["reads"].as_bool().unwrap(), "{case}");
        }
        for case in all("inner_files") {
            let read = ephemeral::files(case["meta"].as_str());
            assert_eq!(read.is_some(), case["reads"].as_bool().unwrap(), "{case}");
        }
    }

    /// As many conversations as can be known: another is not asked for, and
    /// whoever asks is told. Those there are can be opened as before.
    #[test]
    fn past_the_last_conversation_none_is_asked_for() {
        let me = Identity::from_secret([1; 32], "");
        let server = "5e".repeat(32);
        let pins = Pins::new();
        let vault = Vault::new(&me, &server, pins.clone());
        let ask = |vault: &Vault, user: &str| {
            vault.guard(&Request::DmOpen {
                user: user.to_owned(),
            })
        };
        let id = |n: usize| format!("{n:064x}");
        for n in 0..MAX_TALKS {
            ask(&vault, &id(n)).unwrap();
        }
        assert_eq!(ask(&vault, &id(MAX_TALKS)), Err(Error::ManyTalks));
        ask(&vault, &id(3)).unwrap();
        ask(&vault, me.id()).unwrap();
        ask(&vault, "nobody").unwrap();
        // After a lost connection as well, and not on another server.
        let again = Vault::new(&me, &server, pins.clone());
        assert_eq!(ask(&again, &id(MAX_TALKS)), Err(Error::ManyTalks));
        let other = Vault::new(&me, &"5f".repeat(32), pins);
        ask(&other, &id(MAX_TALKS)).unwrap();
    }

    /// The list of an older version counts as it did, and what is written
    /// now is one it reads too.
    #[test]
    fn the_older_list_still_counts() {
        let (server, peer, talk) = ("5e".repeat(32), "ab".repeat(32), "cd".repeat(12));
        let older = format!("{server} {}\n", &peer[..16]);
        let pins = Pins::read(&older);
        assert!(pins.has(&server, &peer) && !pins.has_talk(&server, &talk));
        assert_eq!(pins.text(), older);
        pins.add(&server, [(peer.as_str(), talk.as_str())]);
        let text = pins.text();
        assert!(text.starts_with(&older) && text.len() <= Pins::MOST_TEXT);
        let again = Pins::read(&text);
        assert!(again.has(&server, &peer) && again.has_talk(&server, &talk));
        assert_eq!(again.text(), text);
        // Damaged: what can be read of it is.
        for bad in ["=", "=xy", "x", "=="] {
            let pins = Pins::read(&format!("{server} {bad}\n{older}"));
            assert!(pins.has(&server, &peer), "{bad}");
        }
    }
}
