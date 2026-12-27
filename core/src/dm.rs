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
use crate::wire::{Dm, DmKey, Edit, Ephemeral, Member, Message, Ready};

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
        (proto::one_line(meta) && meta.len() <= MAX_INNER_META && !text.contains('\0'))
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

/// Whether what carries this `meta` is sealed, in whatever form.
pub fn is_sealed(meta: Option<&str>) -> bool {
    // A key can be written with escapes, too.
    meta.filter(|m| m.contains("enc") || m.contains('\\'))
        .and_then(object)
        .is_some_and(|m| m.contains_key("enc"))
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
    if outer.get("enc").and_then(Value::as_u64) != Some(proto::DM_ENC.into()) {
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
    if map.get("enc").and_then(Value::as_u64) != Some(proto::DM_ENC.into())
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
        let size = f.get("s").and_then(Value::as_u64)?;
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
/// valid statement or a sealed message was once seen of. One for a whole
/// program, handed to every session ([`crate::Options::pins`]) and kept
/// between its runs: [`Pins::read`] at the start, [`Pins::on_change`] to
/// write it down. A program that does not keep it starts anew each time, and
/// a server can then begin anew too.
///
/// It has an end ([`Pins::MOST`] people a server, [`Pins::MOST_SERVERS`]
/// servers), and past it **everyone** there counts as remembered: a server
/// that names people by the thousand gets nobody forgotten.
#[derive(Clone, Default)]
pub struct Pins(Arc<PinsInner>);

type OnChange = Box<dyn Fn(&str) + Send + Sync>;

#[derive(Default)]
struct PinsInner {
    by_server: Mutex<BTreeMap<String, BTreeSet<String>>>,
    changed: Mutex<Option<OnChange>>,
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

impl Pins {
    pub const MOST: usize = 4096;
    pub const MOST_SERVERS: usize = 1024;

    pub fn new() -> Self {
        Self::default()
    }

    /// From what [`Pins::text`] wrote: a line for each server, its id and
    /// then those of the people, run together. A line that is not one is
    /// passed over.
    pub fn read(text: &str) -> Self {
        let mut by_server = BTreeMap::new();
        for line in text.lines().take(Self::MOST_SERVERS) {
            let Some((server, people)) = line.split_once(' ') else {
                continue;
            };
            if !proto::is_hex(server, 64) || !proto::is_hex(people, people.len()) {
                continue;
            }
            let (people, _) = people.as_bytes().as_chunks::<PIN_LEN>();
            let people: BTreeSet<String> = people
                .iter()
                .take(Self::MOST)
                .map(|p| String::from_utf8_lossy(p).into_owned())
                .collect();
            by_server.insert(server.to_owned(), people);
        }
        Self(Arc::new(PinsInner {
            by_server: Mutex::new(by_server),
            changed: Mutex::default(),
        }))
    }

    pub fn text(&self) -> String {
        let mut out = String::new();
        for (server, people) in &*locked(&self.0.by_server) {
            out.push_str(server);
            out.push(' ');
            people.iter().for_each(|p| out.push_str(p));
            out.push('\n');
        }
        out
    }

    /// `write` is called with the whole text whenever someone was added, on
    /// whatever thread that happens.
    pub fn on_change(&self, write: impl Fn(&str) + Send + Sync + 'static) {
        *locked(&self.0.changed) = Some(Box::new(write));
    }

    pub fn has(&self, server: &str, peer: &str) -> bool {
        let by_server = locked(&self.0.by_server);
        match by_server.get(server) {
            Some(people) => {
                people.len() >= Self::MOST
                    || peer.get(..PIN_LEN).is_some_and(|p| people.contains(p))
            }
            None => by_server.len() >= Self::MOST_SERVERS,
        }
    }

    fn add<'a>(&self, server: &str, peers: impl IntoIterator<Item = &'a str>) {
        let mut more = false;
        {
            let mut by_server = locked(&self.0.by_server);
            if by_server.len() >= Self::MOST_SERVERS && !by_server.contains_key(server) {
                return;
            }
            for peer in peers {
                let Some(pin) = peer.get(..PIN_LEN) else {
                    continue;
                };
                let people = by_server.entry(server.to_owned()).or_default();
                more |= people.len() < Self::MOST && people.insert(pin.to_owned());
            }
        }
        if more && let Some(write) = &*locked(&self.0.changed) {
            write(&self.text());
        }
    }
}

/// Conversations a session knows, as many as a [`crate::State`] keeps.
/// Another is not passed on: what is written into a channel that is not
/// known to be a conversation goes out as it is.
const MAX_TALKS: usize = crate::state::MAX_DMS;
/// Keys held at once. Made again when it is needed again.
const MAX_KEYS: usize = 64;
/// Statements checked for one `ready`, a signature each; the others when
/// their conversation is looked at.
const MAX_CHECKED: usize = 1000;

/// A statement, in as few bytes as it takes: there is one for every member.
struct Said {
    enc: u32,
    ts: i64,
    sig: [u8; 64],
}

#[derive(Default)]
struct Known {
    /// The other person, by the id of the conversation.
    peers: HashMap<String, String>,
    said: HashMap<String, Said>,
    keys: HashMap<String, Option<Arc<Conversation>>>,
}

/// What one session knows of its conversations, and what seals and opens
/// them.
pub(crate) struct Vault {
    me: Identity,
    server: String,
    pins: Pins,
    known: Mutex<Known>,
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
            pins,
            known: Mutex::default(),
        }
    }

    /// Notes a conversation under the id its two people give it. Says
    /// whether it is one, and is known now.
    fn note(&self, known: &mut Known, channel: &str, peer: &str) -> bool {
        if known.peers.get(channel).is_some_and(|p| p == peer) {
            return true;
        }
        if known.peers.len() >= MAX_TALKS
            || peer == self.me.id()
            || proto::dm_channel_id(&self.server, self.me.id(), peer) != channel
        {
            return false;
        }
        known.peers.insert(channel.to_owned(), peer.to_owned());
        true
    }

    /// A `ready`: who said what, and which conversations there are. One
    /// that is not taken is taken out of it.
    pub fn ready(&self, ready: &mut Ready) {
        let mut known = locked(&self.known);
        known.said.clear();
        for m in &ready.members {
            Self::said(&mut known, m);
        }
        ready
            .dms
            .retain(|dm| self.note(&mut known, &dm.channel, &dm.peer));
        let mut able = Vec::new();
        for dm in ready.dms.iter().take(MAX_CHECKED) {
            if !self.pins.has(&self.server, &dm.peer) && self.stated(&mut known, &dm.peer) {
                able.push(dm.peer.as_str());
            }
        }
        if !able.is_empty() {
            self.pins.add(&self.server, able);
        }
    }

    fn said(known: &mut Known, m: &Member) {
        let said = m.dm_key.as_ref().and_then(|k| {
            let mut sig = [0u8; 64];
            hex::decode_to_slice(&k.sig, &mut sig).ok()?;
            Some(Said {
                enc: k.enc,
                ts: k.ts,
                sig,
            })
        });
        match said {
            Some(said) => known.said.insert(m.id.clone(), said),
            None => known.said.remove(&m.id),
        };
    }

    pub fn member(&self, m: &Member) {
        let mut known = locked(&self.known);
        Self::said(&mut known, m);
        let talk = proto::dm_channel_id(&self.server, self.me.id(), &m.id);
        if known.peers.contains_key(&talk) {
            self.sealed_to(&mut known, &m.id);
        }
    }

    /// A conversation the server tells of: whether it can be taken.
    pub fn dm(&self, dm: &Dm) -> bool {
        self.note(&mut locked(&self.known), &dm.channel, &dm.peer)
    }

    /// Someone was heard in `channel`: if that is what the two of us have,
    /// it is noted, though no server told of it, or an answer would go out
    /// as into a channel. False if there is no room to: then what they said
    /// is not to be passed on.
    pub fn heard(&self, channel: &str, author: &str) -> bool {
        let known = &mut locked(&self.known);
        author == self.me.id()
            || proto::dm_channel_id(&self.server, self.me.id(), author) != channel
            || self.note(known, channel, author)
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

    /// Whether what is said to `peer` goes out sealed. From the first time
    /// it does, it always will.
    fn sealed_to(&self, known: &mut Known, peer: &str) -> bool {
        if self.pins.has(&self.server, peer) {
            return true;
        }
        if !self.stated(known, peer) || self.talk(known, peer).is_none() {
            return false;
        }
        self.pins.add(&self.server, [peer]);
        true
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

    /// The conversation `channel` is, if it is one, and whether it is
    /// sealed. `None` for a channel.
    pub fn seals(&self, channel: &str) -> Option<bool> {
        let mut known = locked(&self.known);
        let peer = known.peers.get(channel)?.clone();
        Some(self.sealed_to(&mut known, &peer))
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
        let mut known = locked(&self.known);
        let Some(peer) = known.peers.get(channel).cloned() else {
            return Ok(None);
        };
        if !self.sealed_to(&mut known, &peer) {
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
            self.note(known, channel, author);
        }
        let peer = known.peers.get(channel)?.clone();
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
        if text.trim().is_empty() {
            return None;
        }
        // Only what one of the two signed is a word of theirs that they can.
        if signed && !self.pins.has(&self.server, &peer) {
            self.pins.add(&self.server, [peer.as_str()]);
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
        let peer = locked(&self.known).peers.get(channel).cloned()?;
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
            if !fit || (files.is_empty() && text.trim().is_empty()) {
                return None;
            }
            if !self.pins.has(&self.server, &peer) {
                self.pins.add(&self.server, [peer.as_str()]);
            }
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
        let payload = proto::dm_key_payload(&self.server, proto::DM_ENC, now);
        Some(DmKey {
            enc: proto::DM_ENC,
            ts: now,
            sig: self.me.sign(&payload),
        })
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
