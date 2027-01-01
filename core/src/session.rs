//! One connection to one server: the handshake, then frames both ways.
//!
//! The server is not trusted any more than the server trusts a client. It
//! has to prove its key before it is told anything; if an earlier visit
//! found another key at this address the connection is refused; and every
//! signature that passes through is checked. Whatever the server sends,
//! this ends at worst in [`Event::Closed`], never in a panic, and never
//! holds more than its queues allow.

use std::collections::{HashMap, HashSet, VecDeque};
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures_util::{SinkExt, StreamExt};
use schatter_proto as proto;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::sync::{Notify, mpsc};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message as WsMessage;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;

use crate::address::Address;
use crate::devices::Devices;
use crate::dm::{Packed, Pins, Purpose, Seals, Vault};
use crate::enc::{Enc, Unsent, Wish, Written};
use crate::error::{Error, Result, brief};
use crate::identity::{Identity, random_hex};
use crate::verify;
use crate::wire::{
    Action, CaseCounts, Frame, Item, MAX_ITEMS, MAX_POKE_TEXT, MAX_TABLE_DATA, MAX_TABLE_USERS,
    Ready, Request,
};

/// How to connect.
#[derive(Debug, Clone)]
pub struct Options {
    /// `https://host[:port]`, or `http://` for a server without TLS.
    pub address: String,
    /// An invite code, for a server this identity is not a member of.
    pub invite: Option<String>,
    /// The claim token a server prints at its first start.
    pub claim: Option<String>,
    /// The id this server had on an earlier visit. A server is its key: if
    /// another one answers at this address, the connection is refused with
    /// [`Error::ServerChanged`]. Keep [`Session::server_id`] after the
    /// first visit and pass it here from then on.
    pub expect_server: Option<String>,
    /// Certificates to trust besides the usual authorities (DER), for a
    /// server with a certificate of its own making.
    pub extra_roots: Vec<Vec<u8>>,
    /// Whom nothing is written to in the clear any more: one for the whole
    /// program, kept between its runs. See [`Pins`].
    pub pins: Pins,
    /// Where the keys of encrypted channels are kept: one for the whole
    /// program. Without it the server tells of no such channel, and nothing
    /// goes into one.
    pub devices: Option<Devices>,
    pub timeouts: Timeouts,
}

#[derive(Debug, Clone, Copy)]
pub struct Timeouts {
    /// For the connection to come up: TCP, TLS and the WebSocket upgrade.
    pub connect: Duration,
    /// For each answer of the handshake.
    pub handshake: Duration,
    /// How long the server may say nothing at all. It pings every 25
    /// seconds, so silence means the connection is dead.
    pub idle: Duration,
    /// How often this side pings. Not zero: [`Session::connect`] refuses
    /// that.
    pub ping: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            connect: Duration::from_secs(15),
            handshake: Duration::from_secs(15),
            idle: Duration::from_secs(70),
            ping: Duration::from_secs(20),
        }
    }
}

impl Options {
    pub fn new(address: &str) -> Self {
        Self {
            address: address.to_owned(),
            invite: None,
            claim: None,
            expect_server: None,
            extra_roots: Vec::new(),
            pins: Pins::new(),
            devices: None,
            timeouts: Timeouts::default(),
        }
    }
}

/// What a session tells whoever runs it.
#[derive(Debug, Clone, PartialEq)]
// Nearly every event is a frame, taken out and matched on at once: a box
// would cost an allocation each and buy nothing.
#[allow(clippy::large_enum_variant)]
pub enum Event {
    /// A frame from the server, signatures checked: see the `verified`
    /// fields of [`crate::wire::Message`] and [`Frame::Deleted`].
    Frame(Frame),
    /// The server passed on something as someone's that they did not sign
    /// (`what` is the frame type). It was dropped.
    Forged { what: &'static str, user: String },
    /// A frame that could not be read. It was dropped.
    Unreadable(String),
    /// The session is over; nothing follows.
    Closed(Closed),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Closed {
    /// This side closed it.
    Local,
    /// The server closed it, or the network did.
    Remote(String),
    /// The server said nothing for too long.
    Silent,
}

/// The largest frame taken from a server. `ready` lists every member and
/// is by far the largest; the server's own bound on what it queues for one
/// connection is 8 MB.
const MAX_FRAME: usize = 16 * 1024 * 1024;
/// Frames waiting to be sent, and events waiting to be taken.
const QUEUE: usize = 256;
/// Frames a server may send during the handshake that are not the answer.
const HANDSHAKE_NOISE: usize = 8;
/// Unreadable frames in a row before the server is given up on.
const MAX_UNREADABLE: u32 = 64;
/// Bytes of frames read and not yet taken, past which nothing more is read
/// until some are: the queue is bounded in bytes as well as in frames.
const MAX_QUEUED: usize = MAX_FRAME;
/// Signatures checked for one frame. A page of history or of the audit log
/// holds at most 100; what a frame lists beyond this is not checked, and so
/// passed on as nobody's word but the server's, so that one frame cannot
/// ask for a hundred thousand checks.
pub(crate) const MAX_CHECKED: usize = 1000;
/// Messages whose channel is remembered, so that the list of who reacted
/// to one can be checked.
const MAX_CHANNELS_SEEN: usize = 4096;

trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}
type Ws = WebSocketStream<Box<dyn Io>>;

/// What a session is known by after the handshake.
#[derive(Debug)]
struct Shared {
    identity: Identity,
    server_id: String,
    peer: SocketAddr,
    /// What seals and opens its conversations.
    vault: Arc<Vault>,
    /// Whether the program keeps keys of encrypted channels.
    device: bool,
}

/// A connected, logged-in session. Dropping it (and every [`Handle`] made
/// from it) closes the connection.
#[derive(Debug)]
pub struct Session {
    handle: Handle,
    events: mpsc::Receiver<(Event, usize)>,
    queued: Arc<Queued>,
}

/// What waits in the queue of events, in bytes as the server sent them.
#[derive(Debug, Default)]
struct Queued {
    bytes: AtomicUsize,
    /// Told when an event is taken.
    taken: Notify,
}

/// The sending half of a session: cheap to clone, usable from any task.
#[derive(Debug, Clone)]
pub struct Handle {
    shared: Arc<Shared>,
    requests: mpsc::Sender<Request>,
    /// What is asked of encrypted channels.
    wishes: mpsc::Sender<Wish>,
}

impl Session {
    /// Connects, checks the server, logs in. Returns the session and what
    /// the server says is there.
    pub async fn connect(identity: &Identity, options: &Options) -> Result<(Session, Ready)> {
        let address = Address::parse(&options.address)?;
        let t = options.timeouts;
        if t.ping.is_zero() {
            return Err(Error::Invalid("a ping period of zero"));
        }
        let (mut ws, peer) = tokio::time::timeout(t.connect, open(&address, options))
            .await
            .map_err(|_| Error::Timeout("connecting"))??;

        // The server proves its key over a number it could not have known.
        let nonce = random_hex::<32>()?;
        send(
            &mut ws,
            &Request::Hello {
                nonce: nonce.clone(),
            },
            t.handshake,
        )
        .await?;
        let (info, server_nonce) = match next_frame(&mut ws, t.handshake).await? {
            Frame::Challenge { v, .. } if v != proto::PROTOCOL_VERSION => {
                return Err(Error::Version(v));
            }
            Frame::Challenge {
                server,
                nonce: n,
                sig,
                ..
            } => {
                if !proto::is_hex(&server.id, 64) {
                    return Err(Error::ServerProof);
                }
                // The nonce goes into what is signed, here and in the login,
                // and must not be able to end a line there; and it is what
                // makes a login good once, so it is as long as the server
                // makes it.
                if !proto::is_hex(&n, 64) {
                    return Err(Error::Protocol("the challenge is not a nonce".into()));
                }
                let proof = proto::server_proof_payload(&nonce, &n);
                if !proto::verify(&server.id, &proof, &sig) {
                    return Err(Error::ServerProof);
                }
                (server, n)
            }
            Frame::Error { code, message, .. } => return Err(refused(code, message)),
            _ => return Err(Error::Protocol("no challenge".into())),
        };
        if let Some(expected) = &options.expect_server
            && *expected != info.id
        {
            return Err(Error::ServerChanged {
                expected: brief(expected, 64),
                found: info.id,
            });
        }

        // The login is signed for this server at this address, so it is
        // worth nothing to any other.
        let host = address.host_header();
        let sig = identity.sign(&proto::auth_payload(&info.id, &host, &server_nonce));
        let auth = Request::Auth {
            user: identity.id().to_owned(),
            sig,
            name: identity.name.clone(),
            host,
            invite: options.invite.clone(),
            claim: options.claim.clone(),
        };
        send(&mut ws, &auth, t.handshake).await?;
        let mut ready = match next_frame(&mut ws, t.handshake).await? {
            Frame::Ready(ready) => *ready,
            Frame::Error { code, message, .. } => return Err(refused(code, message)),
            _ => return Err(Error::Protocol("no answer to the login".into())),
        };
        if ready.server.id != info.id {
            return Err(Error::Protocol("the server changed its id".into()));
        }
        if ready.me.id != identity.id() {
            return Err(Error::Protocol("logged in as someone else".into()));
        }
        ready.mend();
        let mut shelf = Shelf::default();
        shelf.ready(&ready);
        let seen = Seen::default();
        let vault = Arc::new(Vault::new(identity, &info.id, options.pins.clone()));
        vault.ready(&mut ready);
        ready.seals = Some(Seals(vault.clone()));

        let shared = Arc::new(Shared {
            identity: identity.clone(),
            server_id: info.id,
            peer,
            vault,
            device: options.devices.is_some(),
        });
        let (requests, request_rx) = mpsc::channel(QUEUE);
        let (wishes, wish_rx) = mpsc::channel(QUEUE);
        let enc = Enc::new(identity, &shared.server_id, options.devices.clone(), &ready);
        // The others learn that this identity can open what is sealed. Said
        // once: the server keeps it, and a session that has it already
        // says nothing.
        if ready.server.has("dm_enc")
            && let Some(statement) = shared.vault.statement(&ready, now_ms())
        {
            let _ = requests.try_send(Request::DmKey(statement));
        }
        let (event_tx, events) = mpsc::channel(QUEUE);
        let queued = Arc::new(Queued::default());
        // Whatever ends the session, whoever takes its events hears so.
        let last = event_tx.clone();
        let task = tokio::spawn(run(
            ws,
            shared.clone(),
            (request_rx, wish_rx),
            event_tx,
            queued.clone(),
            t,
            (shelf, seen, enc),
        ));
        tokio::spawn(async move {
            if task.await.is_err_and(|e| e.is_panic()) {
                let failed = Closed::Remote("the session failed".into());
                let _ = last.send((Event::Closed(failed), 0)).await;
            }
        });
        Ok((
            Session {
                handle: Handle {
                    shared,
                    requests,
                    wishes,
                },
                events,
                queued,
            },
            ready,
        ))
    }

    /// The next event. After [`Event::Closed`], and only then, `None`.
    ///
    /// Events have to be taken: while more than a few are waiting, nothing
    /// more is read from the server. Requests and pings still go out
    /// meanwhile, and the time the server may be silent starts again once
    /// reading does.
    pub async fn next(&mut self) -> Option<Event> {
        let (event, bytes) = self.events.recv().await?;
        self.queued.bytes.fetch_sub(bytes, Ordering::Relaxed);
        self.queued.taken.notify_one();
        Some(event)
    }

    /// Bytes of frames, as the server sent them, read and not yet taken
    /// with [`Session::next`]. Reading stops while there are more than
    /// about 16 MB.
    pub fn waiting(&self) -> usize {
        self.queued.bytes.load(Ordering::Relaxed)
    }

    pub fn handle(&self) -> Handle {
        self.handle.clone()
    }
}

impl std::ops::Deref for Session {
    type Target = Handle;
    fn deref(&self) -> &Handle {
        &self.handle
    }
}

impl Handle {
    /// The server's id: its public key. Keep it, and pass it as
    /// [`Options::expect_server`] the next time.
    pub fn server_id(&self) -> &str {
        &self.shared.server_id
    }

    /// The id this session is logged in as.
    pub fn user_id(&self) -> &str {
        self.shared.identity.id()
    }

    /// The network address the server was reached at.
    pub fn peer_addr(&self) -> SocketAddr {
        self.shared.peer
    }

    /// Sends a frame as it is. Waits while the queue is full; fails once
    /// the session is closed.
    pub async fn request(&self, request: Request) -> Result<()> {
        self.shared.vault.guard(&request)?;
        self.requests.send(request).await.map_err(|_| Error::Closed)
    }

    /// Waits for a place in the queue and holds it: what is sent through
    /// it goes out in its turn. Fails once the session is closed.
    pub(crate) async fn reserve(&self) -> Result<mpsc::Permit<'_, Request>> {
        self.requests.reserve().await.map_err(|_| Error::Closed)
    }

    /// Writes a message into a channel; returns its id. `meta` is compact
    /// JSON next to the text (what it replies to, its files), signed with it.
    ///
    /// Into a conversation it goes sealed as soon as the other person is
    /// known to be able to open it, and from then on always
    /// ([`crate::dm`]). So do an edit and an ephemeral message.
    ///
    /// Into an encrypted channel it always goes sealed, and waits for that
    /// where the channel is not ready ([`crate::enc`]), two minutes at most:
    /// whether it went out is heard as of every message, with the code
    /// `enc_late` where it did not for that. So do the other two.
    pub async fn say(&self, channel: &str, content: &str, meta: Option<&str>) -> Result<String> {
        let id = new_id()?;
        self.say_as(&id, channel, content, meta).await?;
        Ok(id)
    }

    /// [`Handle::say`] under an id the caller made with [`new_id`], so that
    /// it can show the message before the server has it.
    pub async fn say_as(
        &self,
        id: &str,
        channel: &str,
        content: &str,
        meta: Option<&str>,
    ) -> Result<()> {
        let id = id.to_owned();
        check_id(&id)?;
        let ts = now_ms();
        check_line(channel)?;
        if let Some(meta) = meta {
            check_line(meta)?;
        }
        if proto::is_enc_channel(channel) {
            return self
                .seal(Written::Message, channel, &id, content, meta)
                .await;
        }
        let sealed = self
            .shared
            .vault
            .seal(Purpose::Message, channel, &id, meta, content)?;
        let (meta, content) = match &sealed {
            Some((meta, content)) => (Some(meta.as_str()), content.as_str()),
            None => (meta, content),
        };
        let server = self.server_id();
        let payload = match meta {
            None => proto::message_payload(server, channel, &id, ts, content),
            Some(meta) => proto::message_payload_v2(server, channel, &id, ts, meta, content),
        };
        self.request(Request::Send {
            channel: channel.to_owned(),
            id: id.clone(),
            ts,
            content: content.to_owned(),
            meta: meta.map(str::to_owned),
            sig: self.shared.identity.sign(&payload),
        })
        .await
    }

    /// Replaces the text of one's own message.
    pub async fn edit(
        &self,
        channel: &str,
        id: &str,
        content: &str,
        meta: Option<&str>,
    ) -> Result<()> {
        check_line(channel)?;
        check_line(id)?;
        if let Some(meta) = meta {
            check_line(meta)?;
        }
        if proto::is_enc_channel(channel) {
            check_id(id)?;
            return self.seal(Written::Edit, channel, id, content, meta).await;
        }
        let ts = now_ms();
        let sealed = self
            .shared
            .vault
            .seal(Purpose::Edit, channel, id, meta, content)?;
        let (meta, content) = match &sealed {
            Some((meta, content)) => (Some(meta.as_str()), content.as_str()),
            None => (meta, content),
        };
        let payload = proto::edit_payload(
            self.server_id(),
            channel,
            id,
            ts,
            meta.unwrap_or(""),
            content,
        );
        self.request(Request::Edit {
            channel: channel.to_owned(),
            id: id.to_owned(),
            ts,
            content: content.to_owned(),
            meta: meta.map(str::to_owned),
            sig: self.shared.identity.sign(&payload),
        })
        .await
    }

    /// Adds (`on`) or takes back a reaction.
    pub async fn react(&self, channel: &str, id: &str, emoji: &str, on: bool) -> Result<()> {
        check_line(channel)?;
        check_line(id)?;
        check_line(emoji)?;
        let ts = now_ms();
        let payload = proto::react_payload(self.server_id(), channel, id, ts, on, emoji);
        self.request(Request::React {
            channel: channel.to_owned(),
            id: id.to_owned(),
            emoji: emoji.to_owned(),
            on,
            ts,
            sig: self.shared.identity.sign(&payload),
        })
        .await
    }

    /// Asks `to` for their attention, with a line of text that may be
    /// empty; returns the poke's id, which the server confirms with
    /// `poked` or refuses with an `error` that refers to it.
    pub async fn poke(&self, to: &str, text: &str) -> Result<String> {
        let id = new_id()?;
        self.poke_as(&id, to, text).await?;
        Ok(id)
    }

    /// [`Handle::poke`] under an id the caller made with [`new_id`].
    pub async fn poke_as(&self, id: &str, to: &str, text: &str) -> Result<()> {
        check_id(id)?;
        check_line(to)?;
        if !poke_text_ok(text) {
            return Err(Error::Invalid("a poke longer than a line"));
        }
        let ts = now_ms();
        let payload = proto::poke_payload(self.server_id(), to, id, ts, text);
        self.request(Request::Poke {
            to: to.to_owned(),
            id: id.to_owned(),
            ts,
            text: text.to_owned(),
            sig: self.shared.identity.sign(&payload),
        })
        .await
    }

    /// Deletes a message: one's own, or as a moderator.
    pub async fn delete(&self, channel: &str, id: &str) -> Result<()> {
        check_line(channel)?;
        check_line(id)?;
        let ts = now_ms();
        let payload = proto::delete_payload(self.server_id(), channel, id, ts);
        self.request(Request::Delete {
            channel: channel.to_owned(),
            id: id.to_owned(),
            ts,
            sig: self.shared.identity.sign(&payload),
        })
        .await
    }

    /// Sends an ephemeral message to whoever may see `channel` and is
    /// connected now; returns its id. One with files goes out with
    /// [`Handle::ephemeral_as`]. `ttl`: seconds it is to be shown.
    pub async fn ephemeral(&self, channel: &str, content: &str, ttl: u32) -> Result<String> {
        let id = new_id()?;
        self.ephemeral_as(&id, channel, content, &Packed::default(), ttl)
            .await?;
        Ok(id)
    }

    /// Makes the files of the ephemeral message `id` ready to go into
    /// `channel`: as they are, or sealed where the conversation is. `data`
    /// are their bytes, one for each. Sealing costs what encrypting them
    /// does, some milliseconds for the 8 MB there can be.
    pub fn pack(
        &self,
        channel: &str,
        id: &str,
        files: &[crate::ephemeral::File],
        data: Vec<Arc<Vec<u8>>>,
    ) -> Result<Packed> {
        self.shared.vault.pack(channel, id, files, data)
    }

    /// [`Handle::ephemeral`] under an id the caller made with [`new_id`],
    /// so that it can show the message before the server answers. The files
    /// of [`Handle::pack`] are listed and signed with the text; what it
    /// packed ([`Packed::data`]) follows with [`Handle::eph_piece`] once the
    /// server answers with [`crate::wire::Frame::EphSent`], one piece per
    /// [`crate::wire::Frame::EphAck`].
    pub async fn ephemeral_as(
        &self,
        id: &str,
        channel: &str,
        content: &str,
        files: &Packed,
        ttl: u32,
    ) -> Result<()> {
        use crate::ephemeral as eph;
        check_id(id)?;
        check_line(channel)?;
        if !(eph::MIN_TTL..=eph::MAX_TTL).contains(&ttl) {
            return Err(Error::Invalid("how long it is shown"));
        }
        if proto::is_enc_channel(channel) {
            if !files.is_empty() {
                return Err(Error::Unsealed);
            }
            let what = Written::Ephemeral(ttl);
            return self.seal(what, channel, id, content, None).await;
        }
        let (content, meta) = self
            .shared
            .vault
            .seal_ephemeral(channel, id, files, content)?;
        let ts = now_ms();
        let payload = proto::ephemeral_payload(
            self.server_id(),
            channel,
            id,
            ts,
            ttl,
            meta.as_deref().unwrap_or(""),
            &content,
        );
        self.request(Request::Eph {
            channel: channel.to_owned(),
            id: id.to_owned(),
            ts,
            ttl,
            content,
            meta,
            sig: self.shared.identity.sign(&payload),
        })
        .await
    }

    /// The piece of file `file` of the ephemeral message `id` that starts
    /// at `at`; at most [`crate::ephemeral::MAX_PIECE`] bytes.
    pub async fn eph_piece(&self, id: &str, file: u32, at: u64, piece: &[u8]) -> Result<()> {
        if piece.is_empty() || piece.len() > crate::ephemeral::MAX_PIECE {
            return Err(Error::Invalid("a piece"));
        }
        self.request(Request::EphPiece {
            id: id.to_owned(),
            file,
            at,
            data: crate::ephemeral::encode(piece),
        })
        .await
    }

    /// Stops sending the files of the ephemeral message `id`.
    pub async fn eph_cancel(&self, id: &str) -> Result<()> {
        self.request(Request::EphCancel { id: id.to_owned() }).await
    }

    /// States an action that changes the server; returns its id, which the
    /// server confirms with `acted` or refuses with an `error` that refers
    /// to it.
    pub async fn act(&self, action: &Action) -> Result<String> {
        let id = new_id()?;
        self.act_as(&id, action).await?;
        Ok(id)
    }

    /// [`Handle::act`] under an id the caller made with [`new_id`].
    pub async fn act_as(&self, id: &str, action: &Action) -> Result<()> {
        let id = id.to_owned();
        check_id(&id)?;
        let ts = now_ms();
        let act = serde_json::to_string(action).map_err(|_| Error::Invalid("the action"))?;
        check_line(&act)?;
        let payload = proto::act_payload(self.server_id(), &id, ts, &act);
        self.request(Request::Act {
            id: id.clone(),
            ts,
            act,
            sig: self.shared.identity.sign(&payload),
        })
        .await
    }

    /// States an action to a server from before signed actions (one whose
    /// features lack `act`), the way the web client does: as the older
    /// unsigned frame, for the five things those servers have one for
    /// (making and deleting a channel, renaming the server, making an
    /// invite, setting a role). Nothing else can be said to such a server:
    /// it is [`Error::Invalid`], and nothing is sent. The server answers
    /// without an id: there is no `acted` for these, and an error does not
    /// refer to the request. Not for a server that has `act`, which refuses
    /// these frames.
    pub async fn act_unsigned(&self, action: &Action) -> Result<()> {
        let request = match action {
            Action::ChannelCreate {
                name,
                kind,
                view: None,
            } => {
                check_line(name)?;
                Request::ChannelCreate {
                    name: name.clone(),
                    kind: *kind,
                }
            }
            Action::ChannelDelete { id } => {
                check_id(id)?;
                Request::ChannelDelete { id: id.clone() }
            }
            Action::ServerUpdate {
                name: Some(name),
                invites_by: None,
            } => {
                check_line(name)?;
                Request::ServerRename { name: name.clone() }
            }
            Action::InviteCreate {
                max_uses,
                expires_in,
            } => Request::InviteCreate {
                max_uses: *max_uses,
                expires_in: *expires_in,
            },
            Action::Role { user, role } => {
                if !proto::is_hex(user, 64) {
                    return Err(Error::Invalid("not a user"));
                }
                Request::SetRole {
                    user: user.clone(),
                    role: *role,
                }
            }
            _ => return Err(Error::Invalid("an action this server has no frame for")),
        };
        self.request(request).await
    }
}

/// Encrypted channels ([`crate::enc`]). Each of these only says what is
/// wanted. Those that give an id back are answered like an action, with
/// `acted` or with an `error` that refers to it, whose `code` is one of
/// `enc_not_now`, `enc_no_device` and `enc_closed` where it came to nothing
/// here, or the server's own.
impl Handle {
    async fn wish(&self, wish: Wish) -> Result<()> {
        if !self.shared.device {
            return Err(Error::NoDevice);
        }
        self.wishes.send(wish).await.map_err(|_| Error::Closed)
    }

    /// Something written, for an encrypted channel. What cannot go there is
    /// refused at once, as far as that can be seen from here.
    async fn seal(
        &self,
        what: Written,
        channel: &str,
        id: &str,
        text: &str,
        meta: Option<&str>,
    ) -> Result<()> {
        if text.chars().count() > crate::dm::MAX_CHARS {
            return Err(Error::Invalid("more than a message holds"));
        }
        let map = meta.map(|m| schatter_mls::seal::object(m).unwrap_or_default());
        if map.is_some_and(|m| m.contains_key("files") || m.contains_key("game")) {
            return Err(Error::Unsealed);
        }
        self.wish(Wish::Say(Unsent {
            id: id.to_owned(),
            channel: channel.to_owned(),
            meta: meta.map(str::to_owned),
            text: text.to_owned(),
            what,
            sent: None,
            since: now_ms(),
        }))
        .await
    }

    async fn press(&self, channel: &str, wish: impl FnOnce(String) -> Wish) -> Result<String> {
        if !proto::is_enc_channel(channel) {
            return Err(Error::Invalid("not an encrypted channel"));
        }
        let act = new_id()?;
        self.wish(wish(act.clone())).await?;
        Ok(act)
    }

    /// Makes an encrypted text channel with this person alone in it, its
    /// keeper. Gives the action's id and the channel's.
    pub async fn create_encrypted(&self, name: &str) -> Result<(String, String)> {
        check_line(name)?;
        let channel = schatter_mls::machine::new_channel().map_err(|_| Error::Random)?;
        let (id, name) = (channel.clone(), name.to_owned());
        let act = self
            .press(&channel, |act| Wish::Create {
                act,
                channel: id,
                name,
            })
            .await?;
        Ok((act, channel))
    }

    /// A keeper lets people in, with all their devices.
    pub async fn let_in(&self, channel: &str, users: &[String]) -> Result<String> {
        let users = people(users)?;
        let id = channel.to_owned();
        self.press(channel, |act| Wish::LetIn {
            act,
            channel: id,
            users,
        })
        .await
    }

    /// A keeper takes people out. Not themselves: see [`Handle::leave_channel`].
    pub async fn take_out(&self, channel: &str, users: &[String]) -> Result<String> {
        let users = people(users)?;
        let id = channel.to_owned();
        self.press(channel, |act| Wish::TakeOut {
            act,
            channel: id,
            users,
        })
        .await
    }

    /// A keeper says who the keepers are from now on, all of them.
    pub async fn name_keepers(&self, channel: &str, keepers: &[String]) -> Result<String> {
        let keepers = people(keepers)?;
        let id = channel.to_owned();
        self.press(channel, |act| Wish::Keepers {
            act,
            channel: id,
            keepers,
        })
        .await
    }

    /// A keeper repairs a broken channel: it begins anew with those of
    /// [`crate::wire::Encrypted::repair`] but for `without`.
    pub async fn restart(&self, channel: &str, without: &[String]) -> Result<String> {
        let without = without.to_vec();
        let id = channel.to_owned();
        self.press(channel, |act| Wish::Restart {
            act,
            channel: id,
            without,
        })
        .await
    }

    /// Leaves a channel. Once the server has taken it, all that this device
    /// could read there is gone.
    pub async fn leave_channel(&self, channel: &str) -> Result<String> {
        let id = channel.to_owned();
        self.press(channel, |act| Wish::Leave { act, channel: id })
            .await
    }

    /// The person has looked at who is new
    /// ([`crate::wire::Access::Unproven`]) and says that it is right.
    /// `strangers`: those they were shown. Where somebody else has come since,
    /// this is refused (`enc_not_now`), and they have to look again.
    pub async fn accept(&self, channel: &str, strangers: &[String]) -> Result<String> {
        let strangers = people(strangers)?;
        let id = channel.to_owned();
        self.press(channel, |act| Wish::Accept {
            act,
            channel: id,
            strangers,
        })
        .await
    }

    /// Lets go of a channel that is missing or closed, with all that could be
    /// read there.
    pub async fn forget_channel(&self, channel: &str) -> Result<()> {
        let id = channel.to_owned();
        self.press(channel, |_| Wish::Forget { channel: id })
            .await
            .map(drop)
    }

    /// Takes one of one's own devices back, by [`crate::wire::Gadget::key`].
    pub async fn remove_device(&self, key: &str) -> Result<()> {
        if !proto::is_hex(key, 64) {
            return Err(Error::Invalid("not a device"));
        }
        self.wish(Wish::RemoveDevice {
            key: key.to_owned(),
        })
        .await
    }
}

fn people(users: &[String]) -> Result<Vec<String>> {
    let fits = (1..=schatter_mls::rules::MAX_PEOPLE).contains(&users.len());
    if !fits || !users.iter().all(|u| proto::is_hex(u, 64)) {
        return Err(Error::Invalid("the people"));
    }
    Ok(users.to_vec())
}

impl Handle {
    /// Sits down at table `id` (made if there is none), bound to
    /// `channel`. The server answers with `table`; from then on, until a
    /// `table` with nobody in it, this session takes the table's frames.
    pub async fn table_join(&self, id: &str, channel: &str) -> Result<()> {
        if !proto::valid_id(id) {
            return Err(Error::Invalid("a table id"));
        }
        self.request(Request::TableJoin {
            id: id.to_owned(),
            channel: channel.to_owned(),
        })
        .await
    }

    /// Gets up from table `id`. Nothing more of it is passed on.
    pub async fn table_leave(&self, id: &str) -> Result<()> {
        self.request(Request::TableLeave { id: id.to_owned() })
            .await
    }

    /// Sends `data` to everyone at table `id`, this session included.
    pub async fn table_send(&self, id: &str, data: &[u8]) -> Result<()> {
        if data.is_empty() || data.len() > MAX_TABLE_DATA {
            return Err(Error::Invalid("table data of 1 to 4096 bytes"));
        }
        use base64::Engine as _;
        self.request(Request::TableSend {
            id: id.to_owned(),
            data: base64::engine::general_purpose::STANDARD.encode(data),
        })
        .await
    }
}

/// Ephemeral messages a session may remember having passed on.
const MAX_SEEN: usize = 4096;

/// The ephemeral messages this session passed on that would still count
/// as of now. A server holds the signed message and could hand it out
/// again for as long as it does: once more after it was read and put
/// away. So each is passed on once. This is the memory of one session:
/// a program that connects again has to keep its own.
#[derive(Debug, Default)]
struct Seen {
    /// Author and id, and until when (unix ms) the message stays of now.
    until: HashMap<(String, String), i64>,
}

impl Seen {
    /// Whether this message, which is of now, has not been passed on yet;
    /// it counts as passed on from here. With no room left even after
    /// what ran out was forgotten, nothing more is taken.
    fn first(&mut self, e: &crate::wire::Ephemeral, now: i64) -> bool {
        let key = (e.author.clone(), e.id.clone());
        if self.until.contains_key(&key) {
            return false;
        }
        if self.until.len() >= MAX_SEEN {
            self.until.retain(|_, until| *until >= now);
            if self.until.len() >= MAX_SEEN {
                return false;
            }
        }
        let shown = i64::from(e.ttl).saturating_mul(1000);
        let until =
            e.ts.saturating_add(shown)
                .saturating_add(crate::ephemeral::SLACK_MS);
        self.until.insert(key, until);
        true
    }
}

/// The ids of the items this member holds, as the server said it: all of
/// them in `ready`, and from then on one change at a time. A change is
/// held against it, so that what is passed on always adds up to a shelf
/// that can be, and so that a server adding items for ever adds none past
/// [`MAX_ITEMS`].
#[derive(Debug, Default)]
struct Shelf {
    ids: HashSet<String>,
}

impl Shelf {
    /// A `ready`, mended: what it lists is what is held now.
    fn ready(&mut self, ready: &Ready) {
        self.ids.clear();
        if let Some(cases) = &ready.cases {
            self.ids
                .extend(cases.items.iter().take(MAX_ITEMS).map(|i| i.id.clone()));
        }
    }

    /// A `cases` frame: whether it can be. If so it is taken as said; if
    /// not, nothing of it is.
    fn change(&mut self, cases: &CaseCounts, add: Option<&Item>, drop: Option<&str>) -> bool {
        if drop.is_some_and(|id| !self.ids.contains(id)) {
            return false;
        }
        let after =
            self.ids.len().saturating_sub(usize::from(drop.is_some())) + usize::from(add.is_some());
        if add.is_some_and(|item| !item.sound() || self.ids.contains(&item.id)) || after > MAX_ITEMS
        {
            return false;
        }
        let worn = cases.worn.as_deref().is_none_or(|worn| {
            Some(worn) != drop && (self.ids.contains(worn) || add.is_some_and(|i| i.id == worn))
        });
        if !worn {
            return false;
        }
        if let Some(id) = drop {
            self.ids.remove(id);
        }
        if let Some(item) = add {
            self.ids.insert(item.id.clone());
        }
        true
    }
}

/// Tables a session may hear of at once. A server seats a member at four.
const MAX_TABLES: usize = 16;
/// The longest base64 that decodes to [`MAX_TABLE_DATA`] bytes.
const MAX_TABLE_BASE64: usize = MAX_TABLE_DATA.div_ceil(3) * 4;

/// The tables this session asked to sit at, and who the server last said
/// sits there. Of any other table nothing is passed on, and data is
/// passed on only from someone the server said sits at it.
#[derive(Debug, Default)]
struct Tables {
    seats: HashMap<String, Vec<String>>,
}

impl Tables {
    /// What this side asks for, before it goes out.
    fn asked(&mut self, request: &Request) {
        match request {
            Request::TableJoin { id, .. } => {
                if self.seats.len() < MAX_TABLES || self.seats.contains_key(id) {
                    self.seats.entry(id.clone()).or_default();
                }
            }
            Request::TableLeave { id } => {
                self.seats.remove(id);
            }
            _ => {}
        }
    }

    /// A table frame from the server: passed on, reported, or (`None`)
    /// dropped without a word, for a table this session is not at.
    fn heard(&mut self, frame: Frame) -> Option<Event> {
        match frame {
            Frame::Table { id, channel, users } => {
                let seats = self.seats.get_mut(&id)?;
                let mut seen = std::collections::HashSet::new();
                let sound = users.len() <= MAX_TABLE_USERS
                    && users
                        .iter()
                        .all(|u| proto::is_hex(u, 64) && seen.insert(u.as_str()));
                if !sound {
                    return Some(Event::Unreadable("a table that cannot be".into()));
                }
                if users.is_empty() {
                    self.seats.remove(&id);
                } else {
                    seats.clone_from(&users);
                }
                Some(Event::Frame(Frame::Table { id, channel, users }))
            }
            Frame::TableData { id, from, data, .. } => {
                let seats = self.seats.get(&id)?;
                if !seats.contains(&from) {
                    return Some(Event::Forged {
                        what: "table_data",
                        user: brief(&from, 64),
                    });
                }
                use base64::Engine as _;
                let bytes = (data.len() <= MAX_TABLE_BASE64)
                    .then(|| {
                        base64::engine::general_purpose::STANDARD
                            .decode(data.as_bytes())
                            .ok()
                    })
                    .flatten()
                    .filter(|b| !b.is_empty() && b.len() <= MAX_TABLE_DATA);
                match bytes {
                    Some(bytes) => Some(Event::Frame(Frame::TableData {
                        id,
                        from,
                        data: String::new(),
                        bytes,
                    })),
                    None => Some(Event::Unreadable("table data that does not read".into())),
                }
            }
            other => Some(Event::Frame(other)),
        }
    }
}

/// An id for a message or an action: 20 hex digits nobody else will pick.
pub fn new_id() -> Result<String> {
    random_hex::<10>()
}

/// An id a caller hands in: what the server takes as one, and nothing that
/// ends a line of what is signed.
fn check_id(id: &str) -> Result<()> {
    if !proto::valid_id(id) {
        return Err(Error::Invalid("not an id"));
    }
    Ok(())
}

/// The clock, held to what a server takes.
pub(crate) fn now_ms() -> i64 {
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    i64::try_from(ms)
        .unwrap_or(proto::MAX_TIME_MS)
        .min(proto::MAX_TIME_MS)
}

/// Every signed string is lines; only the text of a message, which comes
/// last, may hold one. A field with a newline would say something else to
/// whoever checks the signature.
fn check_line(field: &str) -> Result<()> {
    if field.contains(['\n', '\r']) {
        return Err(Error::Invalid("a line break where none may be"));
    }
    Ok(())
}

/// What a poke may say, as the server holds senders to it: one line of at
/// most [`MAX_POKE_TEXT`] characters, with nothing that turns it around.
fn poke_text_ok(text: &str) -> bool {
    text.chars().count() <= MAX_POKE_TEXT
        && !text.chars().any(|c| {
            c.is_control()
                || matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{2028}' | '\u{2029}')
        })
}

fn refused(code: String, message: String) -> Error {
    Error::Refused {
        code: brief(&code, 64),
        message: brief(&message, 300),
    }
}

/// TCP, then TLS where the address says so, then the WebSocket upgrade.
async fn open(address: &Address, options: &Options) -> Result<(Ws, SocketAddr)> {
    let net = |e: std::io::Error| Error::Network(brief(&e.to_string(), 200));
    let tcp = TcpStream::connect((address.host.as_str(), address.port))
        .await
        .map_err(net)?;
    let peer = tcp.peer_addr().map_err(net)?;
    // Small frames should not wait for more to come.
    let _ = tcp.set_nodelay(true);
    let io: Box<dyn Io> = if address.tls {
        Box::new(crate::tls::connect(tcp, &address.host, &options.extra_roots).await?)
    } else {
        Box::new(tcp)
    };
    let config = WebSocketConfig::default()
        .max_message_size(Some(MAX_FRAME))
        .max_frame_size(Some(MAX_FRAME));
    let (ws, _) = tokio_tungstenite::client_async_with_config(address.ws_url(), io, Some(config))
        .await
        .map_err(|e| Error::Network(brief(&e.to_string(), 200)))?;
    Ok((ws, peer))
}

/// A frame of the handshake: it may not wait longer than an answer may.
async fn send(ws: &mut Ws, request: &Request, within: Duration) -> Result<()> {
    let text = serde_json::to_string(request).map_err(|_| Error::Invalid("the frame"))?;
    tokio::time::timeout(within, ws.send(WsMessage::Text(text.into())))
        .await
        .map_err(|_| Error::Timeout("the handshake"))?
        .map_err(|e| Error::Network(brief(&e.to_string(), 200)))
}

/// The next frame of the handshake that says something.
async fn next_frame(ws: &mut Ws, within: Duration) -> Result<Frame> {
    let read = async {
        for _ in 0..HANDSHAKE_NOISE {
            match ws.next().await {
                None => return Err(Error::Closed),
                Some(Err(e)) => return Err(Error::Network(brief(&e.to_string(), 200))),
                Some(Ok(WsMessage::Text(text))) => match Frame::parse(text.as_str()) {
                    Ok(Frame::Unknown) => {}
                    Ok(frame) => return Ok(frame),
                    Err(why) => return Err(Error::Protocol(why)),
                },
                Some(Ok(WsMessage::Close(_))) => return Err(Error::Closed),
                Some(Ok(_)) => {}
            }
        }
        Err(Error::Protocol("no answer".into()))
    };
    tokio::time::timeout(within, read)
        .await
        .map_err(|_| Error::Timeout("the handshake"))?
}

/// The life of a session after the handshake.
async fn run(
    mut ws: Ws,
    shared: Arc<Shared>,
    (mut requests, mut wishes): (mpsc::Receiver<Request>, mpsc::Receiver<Wish>),
    events: mpsc::Sender<(Event, usize)>,
    queued: Arc<Queued>,
    t: Timeouts,
    (mut shelf, mut seen, mut enc): (Shelf, Seen, Enc),
) {
    enc.start().await;
    let mut ping = tokio::time::interval(t.ping);
    ping.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut unreadable = 0u32;
    let mut tables = Tables::default();
    let mut channels = Channels::default();
    // When the server was last heard from: anything counts, a pong too.
    let mut heard = tokio::time::Instant::now();
    let mut paused = false;
    let closed = 'session: loop {
        // What encrypted channels have to send and to tell, in that order:
        // it is written down by now.
        while let Some(frame) = enc.send.pop_front() {
            if !crate::dm::leaves(&frame) {
                continue;
            }
            let text = WsMessage::Text(frame.to_string().into());
            if let Err(closed) = write(&mut ws, text, t.idle).await {
                break 'session closed;
            }
        }
        while !enc.tell.is_empty()
            && let Ok(room) = events.try_reserve()
        {
            if let Some(frame) = enc.tell.pop_front() {
                room.send((Event::Frame(frame), 0));
            }
        }
        // While what was read is not taken, nothing more is: the queue is
        // bounded in bytes, not only in frames. What the server says
        // meanwhile waits on the network, so its silence is not counted.
        let reading = queued.bytes.load(Ordering::Relaxed) < MAX_QUEUED
            && events.capacity() > 0
            && enc.tell.is_empty();
        if !reading {
            paused = true;
        } else if paused {
            paused = false;
            heard = tokio::time::Instant::now();
        }
        let rest = enc.rest();
        tokio::select! {
            _ = tokio::time::sleep_until(heard + t.idle), if reading => break Closed::Silent,
            _ = queued.taken.notified(), if !reading => continue,
            _ = events.closed(), if !reading => break Closed::Local,
            received = ws.next(), if reading => {
                let message = match received {
                    None => break Closed::Remote("the connection ended".into()),
                    Some(Err(e)) => break Closed::Remote(brief(&e.to_string(), 200)),
                    Some(Ok(message)) => message,
                };
                heard = tokio::time::Instant::now();
                let text = match message {
                    WsMessage::Text(text) => text,
                    WsMessage::Close(_) => break Closed::Remote("closed by the server".into()),
                    // Pings are answered by the library; nothing else is
                    // part of the protocol.
                    _ => continue,
                };
                let mut ends = false;
                let event = match Frame::parse(text.as_str()) {
                    Ok(Frame::Unknown) => continue,
                    Ok(frame @ (Frame::Table { .. } | Frame::TableData { .. })) => {
                        unreadable = 0;
                        match tables.heard(frame) {
                            Some(event) => event,
                            None => continue,
                        }
                    }
                    Ok(frame) => {
                        unreadable = 0;
                        // The answer to what was said unasked, that this
                        // identity can open what is sealed: nobody waits
                        // for it.
                        if let Frame::Error { reference: Some(r), code, .. } = &frame
                            && r == "dm_key"
                        {
                            if code == "bad_request"
                                && let Some(key) = shared.vault.statement_again()
                                && let Ok(text) = serde_json::to_string(&Request::DmKey(key))
                                && let Err(closed) =
                                    write(&mut ws, WsMessage::Text(text.into()), t.idle).await
                            {
                                break closed;
                            }
                            continue;
                        }
                        let event = check(&shared, frame, now_ms(), &mut shelf, &mut seen, &mut channels);
                        // A server that names another id than the one it
                        // proved is no longer the one that was let in.
                        ends = matches!(event, Event::Forged { what: "server", .. });
                        match event {
                            Event::Frame(frame) => match enc.heard(frame).await {
                                Some(frame) => Event::Frame(frame),
                                None => continue,
                            },
                            event => event,
                        }
                    }
                    Err(why) => {
                        unreadable += 1;
                        if unreadable > MAX_UNREADABLE {
                            break Closed::Remote("nothing the server says can be read".into());
                        }
                        Event::Unreadable(why)
                    }
                };
                // Counted before it can be taken, so it is never taken
                // before it is counted.
                let bytes = text.len();
                queued.bytes.fetch_add(bytes, Ordering::Relaxed);
                // There was room, and nothing else sends but this task
                // (and, once it is over, the one that waits for it).
                match events.try_send((event, bytes)) {
                    Ok(()) => {}
                    Err(mpsc::error::TrySendError::Full(event)) => {
                        if events.send(event).await.is_err() {
                            break Closed::Local;
                        }
                    }
                    Err(mpsc::error::TrySendError::Closed(_)) => break Closed::Local,
                }
                if ends {
                    break Closed::Remote("the server named another id than the one it proved".into());
                }
            }
            request = requests.recv() => {
                // Every handle is gone: nobody is left to speak or listen.
                let Some(request) = request else { break Closed::Local };
                tables.asked(&request);
                let Some(request) = enc.leaving(request) else { continue };
                // Not all that is sent comes by way of `Handle::request`.
                if !crate::dm::leaves(&request) { continue }
                let Ok(text) = serde_json::to_string(&request) else { continue };
                if let Err(closed) = write(&mut ws, WsMessage::Text(text.into()), t.idle).await {
                    break closed;
                }
            }
            Some(wish) = wishes.recv() => enc.wish(wish).await,
            _ = tokio::time::sleep(rest.unwrap_or_default()), if rest.is_some() => {
                enc.tick().await;
            }
            _ = ping.tick() => {
                if let Err(closed) = write(&mut ws, WsMessage::Ping(Default::default()), t.idle).await {
                    break closed;
                }
            }
        }
    };
    let _ = tokio::time::timeout(Duration::from_secs(1), ws.close(None)).await;
    let _ = events.send((Event::Closed(closed), 0)).await;
}

/// Writes one message. A server that takes nothing makes a write wait; it
/// may not wait longer than the server may be silent.
async fn write(
    ws: &mut Ws,
    message: WsMessage,
    within: Duration,
) -> std::result::Result<(), Closed> {
    match tokio::time::timeout(within, ws.send(message)).await {
        Err(_) => Err(Closed::Silent),
        Ok(Err(e)) => Err(Closed::Remote(brief(&e.to_string(), 200))),
        Ok(Ok(())) => Ok(()),
    }
}

/// The channels of messages that passed through this session, verified,
/// the oldest forgotten first: a `reactions` frame does not name the
/// channel its signatures were made for.
#[derive(Debug, Default)]
struct Channels {
    channels: HashMap<String, String>,
    order: VecDeque<String>,
}

impl Channels {
    fn note(&mut self, m: &crate::wire::Message) {
        if !m.verified || self.channels.contains_key(&m.id) {
            return;
        }
        if self.order.len() >= MAX_CHANNELS_SEEN
            && let Some(old) = self.order.pop_front()
        {
            self.channels.remove(&old);
        }
        self.order.push_back(m.id.clone());
        self.channels.insert(m.id.clone(), m.channel.clone());
    }
}

/// Checks the signatures a frame carries and says so in it; what is passed
/// on as someone's without their signature is not passed on.
fn check(
    shared: &Shared,
    mut frame: Frame,
    now: i64,
    shelf: &mut Shelf,
    seen: &mut Seen,
    channels: &mut Channels,
) -> Event {
    let (server_id, me) = (shared.server_id.as_str(), shared.identity.id());
    let vault = &shared.vault;
    // What is only passed on is not, if it is larger than any server sends.
    if !frame.bounded() {
        return Event::Unreadable("a frame larger than any server sends".into());
    }
    match &mut frame {
        // The server and the login were proven at the handshake; a ready
        // that names others would make what was signed for one pass for
        // the other.
        Frame::Ready(ready) if ready.server.id != server_id || ready.me.id != me => {
            return Event::Forged {
                what: "ready",
                user: brief(&ready.me.id, 64),
            };
        }
        // What a server says of cards and cases is its word alone; it is
        // held to what such a thing can be, and what cannot be is not
        // passed on.
        Frame::Ready(ready) => {
            ready.mend();
            shelf.ready(ready);
            vault.ready(ready);
            ready.seals = Some(Seals(vault.clone()));
        }
        // The same for what the server says of itself later.
        Frame::Server { server } if server.id != server_id => {
            return Event::Forged {
                what: "server",
                user: brief(&server.id, 64),
            };
        }
        // A challenge belongs to the handshake. One after it that names
        // another id is the same as such a `server`; one that names this
        // server is not what any server sends.
        Frame::Challenge { server, .. } if server.id != server_id => {
            return Event::Forged {
                what: "server",
                user: brief(&server.id, 64),
            };
        }
        Frame::Challenge { .. } => {
            return Event::Unreadable("a challenge after the login".into());
        }
        // What a server says in an error is quoted, in a few words.
        Frame::Error {
            code,
            message,
            reference,
            call,
        } => {
            *code = brief(code, 64);
            *message = brief(message, 300);
            // What it refers to is an id, or a word such as `voice_join`;
            // the server sends no more than 64 bytes of it.
            let word = |r: &str| {
                !r.is_empty()
                    && r.len() <= 64
                    && r.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            };
            if reference.as_deref().is_some_and(|r| !word(r)) {
                *reference = None;
            }
            // Named by this client; a name it cannot have given is nothing.
            if call
                .as_deref()
                .is_some_and(|id| !schatter_proto::valid_id(id))
            {
                *call = Some(String::new());
            }
        }
        // What is kept by the thousand is held to the size it can have
        // (`wire::MAX_NAME_BYTES` and the like) before it is passed on.
        Frame::Member { member } if !member.sound() => {
            return Event::Unreadable("a member larger than one can be".into());
        }
        Frame::Channel { channel } if !channel.sound() => {
            return Event::Unreadable("a channel larger than one can be".into());
        }
        // Everyone's words there would stand as said between two, and what
        // was meant for one person would be written as for all.
        Frame::Channel { channel } if !vault.is_channel(&channel.id) => {
            return Event::Unreadable("a conversation that is called a channel".into());
        }
        Frame::VoiceState { state } if !state.sound() => {
            return Event::Unreadable("a voice state larger than one can be".into());
        }
        Frame::Message { m } if !m.sound() => {
            return Event::Unreadable("a message larger than one can be".into());
        }
        Frame::Edited { content, meta, .. }
            if content.len() > crate::wire::MAX_TEXT_BYTES
                || meta
                    .as_ref()
                    .is_some_and(|m| m.len() > crate::wire::MAX_META_BYTES) =>
        {
            return Event::Unreadable("an edit larger than a message can be".into());
        }
        Frame::Members { members } => members.retain(|m| m.sound()),
        Frame::Member { member } => {
            member.mend();
            vault.member(member);
        }
        // What a share is called is shown beside a name: a title that
        // cannot be is taken out, and the rest of the state is passed on.
        Frame::VoiceState { state } => state.mend(),
        // Every client in a call decodes it: no picture but a small one.
        Frame::CameraSnap { data, .. } if crate::wire::read_still(data).is_none() => {
            return Event::Unreadable("a camera's still that is none".into());
        }
        Frame::Cases {
            cases,
            add,
            drop,
            gained,
            by,
        } => {
            let known = matches!(by.as_deref(), None | Some("time" | "gift"));
            if !known
                || gained.is_some_and(|n| n > cases.n)
                || !shelf.change(cases, add.as_ref(), drop.as_deref())
            {
                return Event::Unreadable("cases that cannot be".into());
            }
        }
        Frame::CaseOpened { item } | Frame::CaseCrafted { item } => {
            if !item.sound() {
                return Event::Unreadable("an item that cannot be".into());
            }
        }
        Frame::Poke {
            from,
            id,
            ts,
            text,
            sig,
        } => {
            if !verify::poke(server_id, me, from, id, *ts, text, sig) {
                return Event::Forged {
                    what: "poke",
                    user: brief(from, 64),
                };
            }
            // Signed, and still not what a sender may say: a poke is shown
            // on its own, as one short line.
            if !poke_text_ok(text) {
                return Event::Unreadable("a poke longer than a line".into());
            }
        }
        // An ephemeral message is only someone's words, so one they did not
        // sign is dropped; and only of now, so one from another time is
        // too: a server must not be able to hand out an old one again.
        Frame::Eph { e } => {
            if !verify::ephemeral(server_id, e) {
                return Event::Forged {
                    what: "eph",
                    user: brief(&e.author, 64),
                };
            }
            if !crate::ephemeral::fresh(e, now) {
                return Event::Unreadable("an ephemeral message from another time".into());
            }
            if !seen.first(e, now) {
                return Event::Unreadable("an ephemeral message a second time".into());
            }
            if !vault.heard(&e.channel, &e.author) {
                return Event::Unreadable("more conversations than anyone has".into());
            }
            vault.open_ephemeral(e);
        }
        // A conversation is known by the id its two people give it; under
        // any other a server could file one person's public words as said
        // in private, or the other way round.
        // Its id is a hash of the other person's, so it says nothing of
        // how large they are.
        Frame::Dm { dm } if !dm.sound() => {
            return Event::Unreadable("a conversation larger than one can be".into());
        }
        Frame::Dm { dm } if dm.channel != proto::dm_channel_id(server_id, me, &dm.peer) => {
            return Event::Unreadable("a conversation under an id that is not its own".into());
        }
        // Not known to be one, it would be written in as in a channel.
        Frame::Dm { dm } if !vault.dm(dm) => {
            return Event::Unreadable("more conversations than anyone has".into());
        }
        Frame::Dm { dm } => dm.mend(),
        Frame::Message { m } => {
            m.verified = verify::message(server_id, m);
            channels.note(m);
            vault.open_message(m);
        }
        Frame::Edited {
            channel,
            id,
            content,
            meta,
            edit,
            opened,
        } => *opened = vault.open_edit(channel, id, content, meta.as_deref(), edit),
        Frame::History { messages, .. } | Frame::Messages { messages, .. } => {
            messages.retain(|m| m.sound());
            for (at, m) in messages.iter_mut().enumerate() {
                if at < MAX_CHECKED {
                    m.verified = verify::message(server_id, m);
                    channels.note(m);
                    vault.open_message(m);
                } else if crate::dm::is_sealed(m.meta.as_deref()) {
                    crate::dm::shut(m);
                }
            }
        }
        // Who reacted, to a message this session has seen, and so knows the
        // channel of: each is checked, and whoever did not sign is left out.
        Frame::Reactions { id, items } => {
            let Some(channel) = channels.channels.get(id.as_str()) else {
                return Event::Unreadable("who reacted to a message not seen here".into());
            };
            let mut checked = 0;
            items.retain(|r| {
                checked += 1;
                checked <= MAX_CHECKED && verify::reaction_item(server_id, channel, id, r)
            });
        }
        Frame::Reaction {
            channel,
            id,
            user,
            emoji,
            on,
            ts,
            sig,
        } => {
            if !verify::reaction(server_id, channel, id, user, emoji, *on, *ts, sig) {
                return Event::Forged {
                    what: "reaction",
                    user: brief(user, 64),
                };
            }
        }
        Frame::Deleted {
            channel,
            id,
            by,
            ts,
            sig,
            verified,
        } => *verified = verify::deleted(server_id, channel, id, by, *ts, sig),
        Frame::Audit { entries, next, .. } => {
            for e in entries.iter_mut().take(MAX_CHECKED) {
                e.verified = verify::audit(server_id, e);
            }
            // Entries are counted from one: no other place is one to go
            // on from.
            *next = next.filter(|n| *n > 0);
        }
        _ => {}
    }
    Event::Frame(frame)
}
