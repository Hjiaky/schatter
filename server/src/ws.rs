//! One WebSocket connection: handshake, then request dispatch.

use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use axum::extract::ws::{Message as WsMessage, WebSocket};
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use schatter_proto::{
    MAX_STILL_LEN, MAX_STILL_SIDE, command_ok, is_enc_channel, is_invisible, valid_id,
};
use tokio::sync::mpsc;

use crate::app::{
    App, Asked, CaseChange, Out, Outbox, Perm, all_listed, open_to_guests, restricted, sees,
};
use crate::auth;
use crate::budget::{Budgets, TokenBucket};
use crate::db::{self, Audit, InsertMessage, NewMessage, Page};
use crate::ephemeral;
use crate::files::Refused;
use crate::layers::{self, Layer, Layers};
use crate::proto::*;
use crate::voice::SessionId;
use schatter_mls::message::Outer;

#[path = "ws_mls.rs"]
mod mls;

/// What a client has for logging in, from opening the WebSocket to its
/// `auth`. The TLS handshake before it has a limit of its own in `limits.rs`.
const LOGIN_TIMEOUT: Duration = Duration::from_secs(20);
const PING_INTERVAL: Duration = Duration::from_secs(25);
/// The longest a connection may go without a frame from the client. The
/// idle time in `limits.rs` is shorter but counts bytes in either direction,
/// and the pings written here keep it from running out.
const SILENCE_TIMEOUT: Duration = Duration::from_secs(90);
/// What a connection may send before it has logged in. `hello` and `auth`
/// are two frames of well under a kilobyte; a client has no reason to send
/// more, and one that has not said who it is has no budget to draw on.
const HANDSHAKE_FRAMES: u32 = 8;
const HANDSHAKE_BYTES: usize = 16 * 1024;

type Sink = SplitSink<WebSocket, WsMessage>;
type Stream = SplitStream<WebSocket>;

/// A request that could not be fulfilled; reported to the client as `error`.
struct Reject {
    code: &'static str,
    message: String,
    r#ref: Option<String>,
    /// Only one that was found to be an id ([`schatter_proto::valid_id`]).
    call: Option<String>,
}

impl Reject {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        // A message may quote what the client sent; never at length.
        let mut message = message.into();
        if message.len() > MAX_ERROR_LEN {
            let cut = (0..=MAX_ERROR_LEN)
                .rev()
                .find(|at| message.is_char_boundary(*at))
                .unwrap_or(0);
            message.truncate(cut);
            message.push('…');
        }
        Self {
            code,
            message,
            r#ref: None,
            call: None,
        }
    }
    fn bad(message: impl Into<String>) -> Self {
        Self::new("bad_request", message)
    }
    fn forbidden() -> Self {
        Self::new("forbidden", "You are not allowed to do that.")
    }
    /// What a guest may not do on a server in guest mode, where it is no
    /// secret that there is something to do.
    fn guest() -> Self {
        Self::new(
            "guest",
            "Guests cannot do that here. A moderator can make you a member.",
        )
    }
    fn not_found(what: &str) -> Self {
        Self::new("not_found", format!("{what} not found."))
    }
    /// Names the request the error is about. An id longer than any valid
    /// one is not echoed.
    fn with_ref(mut self, r: &str) -> Self {
        if r.len() <= MAX_REF_LEN {
            self.r#ref = Some(r.to_owned());
        }
        self
    }
    fn into_msg(self) -> ServerMsg {
        ServerMsg::Error {
            code: self.code,
            message: self.message,
            r#ref: self.r#ref,
            call: self.call,
        }
    }
}

impl From<anyhow::Error> for Reject {
    fn from(e: anyhow::Error) -> Self {
        tracing::error!("internal error: {e:#}");
        Reject::new("internal", "Internal server error.")
    }
}

type Reply<T = ()> = std::result::Result<T, Reject>;

/// With more than this queued for a connection, it is given nothing more
/// that it has to ask for.
const MAX_UNREAD_TO_ASK: usize = 1024 * 1024;

/// Bytes of an error's text and of the id it refers to.
const MAX_ERROR_LEN: usize = 300;
const MAX_REF_LEN: usize = 64;

pub async fn handle(app: Arc<App>, socket: WebSocket, ip: Option<IpAddr>) {
    let (mut sink, mut stream) = socket.split();

    let asked = tokio::time::timeout(LOGIN_TIMEOUT, handshake(&app, &mut sink, &mut stream));
    let Ok(Ok(Some(asking))) = asked.await else {
        let _ = sink.close().await;
        return;
    };

    // Letting someone in is one turn like a request is, from the look at
    // the ban list to the `ready` they are sent: nothing that happens to
    // them (a ban, a kick) can fall between being admitted and being known
    // as connected, where nobody would find a connection to end.
    let (outbox, rx) = Outbox::new();
    let entered = {
        let _turn = app.turn().await;
        enter(&app, asking, &outbox, ip)
    };
    let (session, user, budgets) = match entered {
        Ok(entered) => entered,
        Err(reject) => {
            let reason = reject.into_msg();
            let told = send(&mut sink, &reason);
            let _ = tokio::time::timeout(Duration::from_secs(5), told).await;
            let _ = sink.close().await;
            return;
        }
    };
    let mut writer = tokio::spawn(write_loop(sink, rx, outbox.clone()));
    // From here on, whichever way this function is left, a panic included,
    // the connection is forgotten again.
    let _leaving = Leaving {
        app: app.clone(),
        session,
        user: user.clone(),
        writer: writer.abort_handle(),
    };

    let conn = Conn {
        app: app.clone(),
        session,
        user,
        budgets,
    };
    tokio::select! {
        () = conn.run(&mut stream) => {}
        // A client that stops reading is disconnected instead of being
        // allowed to make the server buffer without bound.
        _ = outbox.overflowed() => {
            // A member's doing, as often as they connect: not for the log.
            tracing::debug!("session {session} dropped: it is not reading what it is sent");
        }
        // The user is no longer a member. Let the writer finish what is
        // queued (the reason), then stop listening to them.
        _ = outbox.closed() => {
            let _ = tokio::time::timeout(Duration::from_secs(5), &mut writer).await;
        }
    }
}

/// What a client said to be let in, once the server has shown who it is.
struct Asking {
    server_nonce: String,
    user: String,
    sig: String,
    name: String,
    host: String,
    invite: Option<String>,
    claim: Option<String>,
}

/// Admits, counts, registers and greets, in one turn. Returns the session,
/// the member's id and their budgets.
fn enter(
    app: &Arc<App>,
    asking: Asking,
    outbox: &Outbox,
    ip: Option<IpAddr>,
) -> Reply<(SessionId, String, Arc<Budgets>)> {
    let Admitted {
        member: mut me,
        counted,
        claimed,
    } = admit(app, &asking, ip)?;
    // Who was owner is an admin now, and the new one may be here already on
    // other connections. Told before anything below can turn this one away:
    // the server has changed hands either way.
    if claimed {
        // No mute of a moderator's holds for an owner (`db::set_owner`).
        app.voice_gag(&me.id, false);
        if let Err(e) = resync(app, None) {
            tracing::error!("telling everyone of the new owner: {e:#}");
        }
    }
    // Coming and going is told to everyone and each arrival is sent the
    // whole server, so a member can only connect so often. Counted in
    // `admit` already where the member was known.
    let budgets = app.budgets(&me.id);
    if !counted && !budgets.logins.take() {
        return Err(connecting_too_often());
    }
    let Some((session, came_online)) = app.register(&me.id, outbox.clone(), ip) else {
        return Err(Reject::new(
            "rate_limited",
            "This identity is connected from too many places at once.",
        ));
    };
    me.online = true;
    let greeted = (|| -> Result<()> {
        let (ready, names) = ready_for(app, &Common::read(app)?, &me, false)?;
        app.send_to(session, &ready);
        if let Some(names) = names {
            app.send_to(session, &names);
        }
        Ok(())
    })();
    if let Err(e) = greeted {
        app.unregister(session);
        return Err(e.into());
    }
    let user = me.id.clone();
    if came_online {
        app.broadcast(&ServerMsg::Member { member: me });
    }
    Ok((session, user, budgets))
}

/// What ends with a connection: its place among the sessions, its writer,
/// and, if it was the member's last, their being online.
struct Leaving {
    app: Arc<App>,
    session: SessionId,
    user: String,
    writer: tokio::task::AbortHandle,
}

impl Leaving {
    fn leave(app: &App, session: SessionId, user: &str) {
        let went_offline = app.unregister(session);
        if went_offline && let Ok(Some(member)) = app.db.user(user) {
            app.broadcast(&ServerMsg::Member { member });
        }
    }
}

impl Drop for Leaving {
    fn drop(&mut self) {
        self.writer.abort();
        let (app, session, user) = (self.app.clone(), self.session, self.user.clone());
        // In turn with the requests, like everything that changes who is
        // here and who is in voice. Waiting for the turn cannot be done
        // here, so a task does it. This may also run while a panic unwinds,
        // and a second one would end the process: nothing gets out of it.
        match tokio::runtime::Handle::try_current() {
            Ok(runtime) => {
                runtime.spawn(async move {
                    let _turn = app.turn().await;
                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        Leaving::leave(&app, session, &user)
                    }));
                });
            }
            // The runtime is gone: so is everyone who could be told.
            Err(_) => {
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    Leaving::leave(&app, session, &user)
                }));
            }
        }
    }
}

async fn write_loop(mut sink: Sink, mut rx: mpsc::UnboundedReceiver<Out>, outbox: Outbox) {
    let mut ping = tokio::time::interval(PING_INTERVAL);
    ping.tick().await;
    loop {
        tokio::select! {
            out = rx.recv() => match out {
                Some(Out::Frame(frame)) => {
                    if sink.send(WsMessage::Text(frame.as_ref().into())).await.is_err() {
                        break;
                    }
                    outbox.written(frame.len());
                }
                Some(Out::Close) | None => break,
            },
            _ = ping.tick() => {
                if sink.send(WsMessage::Ping(Default::default())).await.is_err() {
                    break;
                }
            }
        }
    }
    let _ = sink.close().await;
}

async fn send(sink: &mut Sink, msg: &ServerMsg) -> Result<()> {
    let text = serde_json::to_string(msg)?;
    sink.send(WsMessage::Text(text.into())).await?;
    Ok(())
}

/// What a client sent.
enum Incoming {
    Msg(ClientMsg),
    Malformed(serde_json::Error),
    /// A ping, a pong or a binary frame: nothing to act on, but read and
    /// therefore counted like everything else.
    Other,
}

/// The error for a frame that is not one: where it went wrong and what
/// kind of wrong, never serde's description, which quotes what was sent
/// (an unknown kind, a string of the wrong type) and so would hand text
/// someone else chose to whatever shows the error.
fn malformed(e: &serde_json::Error) -> Reject {
    use serde_json::error::Category;
    let kind = match e.classify() {
        Category::Io => "unreadable",
        Category::Syntax => "not JSON",
        Category::Data => "not a frame of this protocol",
        Category::Eof => "cut short",
    };
    Reject::bad(format!(
        "Malformed message: {kind} (line {}, column {}).",
        e.line(),
        e.column()
    ))
}

/// Next frame from the client, `None` when the connection is over.
async fn next_frame(stream: &mut Stream) -> Option<Incoming> {
    // Clients answer our pings, so silence this long means the peer is
    // gone and the connection is only holding resources.
    let frame = tokio::time::timeout(SILENCE_TIMEOUT, stream.next())
        .await
        .ok()?;
    match frame? {
        Ok(WsMessage::Text(text)) => Some(match serde_json::from_str(text.as_str()) {
            Ok(msg) => Incoming::Msg(msg),
            Err(e) => Incoming::Malformed(e),
        }),
        Ok(WsMessage::Close(_)) | Err(_) => None,
        Ok(_) => Some(Incoming::Other),
    }
}

/// What is left of [`HANDSHAKE_FRAMES`] and [`HANDSHAKE_BYTES`].
struct Allowance {
    frames: u32,
    bytes: usize,
}

/// Next JSON frame during the handshake, which the caller puts a time limit
/// on. `None`: the connection is over, the frame was not one, or the
/// client sent more before logging in than it may.
async fn next_msg(stream: &mut Stream, left: &mut Allowance) -> Option<ClientMsg> {
    loop {
        let frame = tokio::time::timeout(SILENCE_TIMEOUT, stream.next())
            .await
            .ok()??
            .ok()?;
        let len = match &frame {
            WsMessage::Text(text) => text.len(),
            WsMessage::Binary(data) | WsMessage::Ping(data) | WsMessage::Pong(data) => data.len(),
            WsMessage::Close(_) => return None,
        };
        left.frames = left.frames.checked_sub(1)?;
        left.bytes = left.bytes.checked_sub(len)?;
        if let WsMessage::Text(text) = frame {
            return serde_json::from_str(text.as_str()).ok();
        }
    }
}

/// Mutual authentication. Returns the authenticated member, or `None` if the
/// client was turned away (it has been told why).
async fn handshake(app: &App, sink: &mut Sink, stream: &mut Stream) -> Result<Option<Asking>> {
    let mut left = Allowance {
        frames: HANDSHAKE_FRAMES,
        bytes: HANDSHAKE_BYTES,
    };
    let Some(ClientMsg::Hello {
        nonce: client_nonce,
    }) = next_msg(stream, &mut left).await
    else {
        return Ok(None);
    };
    if !auth::is_hex(&client_nonce, 64) {
        send(sink, &Reject::bad("Invalid nonce.").into_msg()).await?;
        return Ok(None);
    }

    // Prove we hold the server key, and challenge the client to do the same.
    let server_nonce = auth::random_hex::<32>();
    send(
        sink,
        &ServerMsg::Challenge {
            v: PROTOCOL_VERSION,
            server: app.server_info(),
            sig: app
                .key
                .sign(&auth::server_proof_payload(&client_nonce, &server_nonce)),
            nonce: server_nonce.clone(),
        },
    )
    .await?;

    let Some(ClientMsg::Auth {
        user,
        sig,
        name,
        host,
        invite,
        claim,
    }) = next_msg(stream, &mut left).await
    else {
        return Ok(None);
    };
    Ok(Some(Asking {
        server_nonce,
        user,
        sig,
        name,
        host,
        invite,
        claim,
    }))
}

fn connecting_too_often() -> Reject {
    Reject::new(
        "rate_limited",
        "This identity is connecting too often. Try again in a moment.",
    )
}

/// Someone who may come in.
struct Admitted {
    member: Member,
    /// Whether this login was counted against the member's `logins`
    /// already, which is done before the database is asked where the
    /// server knows their budgets.
    counted: bool,
    /// Whether this login made them the owner.
    claimed: bool,
}

/// Who may come in.
fn admit(app: &App, asking: &Asking, ip: Option<IpAddr>) -> Reply<Admitted> {
    let Asking {
        server_nonce,
        user,
        sig,
        name,
        host,
        invite,
        claim,
    } = asking;
    if !auth::one_line(host) || host.len() > 255 {
        return Err(Reject::bad("Invalid host."));
    }
    // Binding the signature to our host stops another server from relaying
    // this login to us. With several domains, each of them is our host.
    if let Some(expected) = app.cfg.public_host()
        && !app.cfg.is_own_host(host)
    {
        return Err(Reject::new(
            "bad_signature",
            format!("This server is reachable at {expected}, not {host}."),
        ));
    }
    let payload = auth::auth_payload(app.key.id(), host, server_nonce);
    if !auth::verify(user, &payload, sig) {
        return Err(Reject::new("bad_signature", "Signature check failed."));
    }
    // Who connects too often is told so before anything is read or
    // written. A key the server holds no budgets for has all of its
    // logins left, and is counted once it is let in (`enter`): budgets are
    // not made here for every key that can sign.
    let counted = match app.known_budgets(user) {
        Some(budgets) if !budgets.logins.take() => return Err(connecting_too_often()),
        Some(_) => true,
        None => false,
    };

    let existing = app.db.user(user)?;
    // A ban is checked before anything that could let them back in.
    if existing.is_none()
        && let Some(ban) = app.db.active_ban(user)?
    {
        let reason = ban
            .reason
            .map(|r| format!(" Reason: {r}"))
            .unwrap_or_default();
        return Err(Reject::new(
            "banned",
            format!("You are banned from this server.{reason}"),
        ));
    }

    // The claim token turns whoever presents it first into the owner.
    let claims_ownership = match claim.as_deref() {
        Some(token) if !token.is_empty() => {
            // What has not the form of a code is none, and is not compared.
            let valid = auth::is_code(token)
                && app.db.meta("claim_token")?.is_some_and(|expected| {
                    constant_time_eq(expected.as_bytes(), token.as_bytes())
                })
                && crate::claim_is_fresh(&app.db)?;
            if !valid {
                return Err(Reject::new(
                    "forbidden",
                    "This claim link is not valid (anymore).",
                ));
            }
            true
        }
        _ => false,
    };

    let mut member = match existing {
        Some(member) => member,
        None => {
            // Only who is new here: members at the address of someone
            // banned, the owner among them, are not to be locked out.
            if !claims_ownership && ip.is_some_and(|ip| app.is_blocked(ip)) {
                return Err(Reject::new("banned", "You cannot join this server."));
            }
            let name = clean_name(name, MAX_NAME_LEN)
                .ok_or_else(|| bad_name(name, "Names", MAX_NAME_LEN))?;
            // Someone who left comes back the way a stranger gets in,
            // and only so often. Looked at before an invite is used up for
            // it and counted once they are in, all within this turn: an
            // attempt that fails for another reason costs nothing here.
            let budgets = app.budgets(user);
            let joins = &budgets.joins;
            let often = || {
                Reject::new(
                    "rate_limited",
                    "This identity has joined this server too often. Try again later.",
                )
            };
            if !claims_ownership && app.cfg.open && !joins.has_one() {
                return Err(often());
            }
            // After that: whoever is turned away for coming too often
            // must not use up what the server admits in an hour.
            if !claims_ownership && app.cfg.open && !app.admit_new_identity(ip) {
                return Err(Reject::new(
                    "rate_limited",
                    "This server is admitting new people slowly right now. Try again later.",
                ));
            }
            if !claims_ownership && !app.cfg.open {
                // A code has one form; what has another is not looked up.
                // The use and the member are written together.
                let code = invite.as_deref().filter(|code| auth::is_code(code));
                match code {
                    Some(_) if !joins.has_one() => return Err(often()),
                    // Used only while its maker may still invite (R01-1),
                    // and written with the member in one transaction
                    // (R03-9).
                    Some(code) if app.db.admit_invited(user, &name, code)? => {}
                    _ => {
                        return Err(Reject::new(
                            "invite_required",
                            "You need a valid invite to join this server.",
                        ));
                    }
                }
            } else {
                app.db.admit_user(user, &name, None)?;
            }
            joins.take();
            // As the database has them now: someone who comes back may
            // bring a timeout along.
            app.db
                .user(user)?
                .ok_or_else(|| anyhow::anyhow!("a member just admitted is not there"))?
        }
    };

    if claims_ownership {
        // The link was looked at above and letting someone in is one turn,
        // so no other login can have used it since. Only `--reset-owner`,
        // which is another process, can have replaced it in between: then
        // a newcomer is refused here and has been admitted above (see
        // "Known gaps" in the architecture document).
        if !app
            .db
            .claim_ownership(user, claim.as_deref().unwrap_or_default())?
        {
            return Err(Reject::new(
                "forbidden",
                "This claim link is not valid (anymore).",
            ));
        }
        member = app
            .db
            .user(user)?
            .ok_or_else(|| anyhow::anyhow!("the new owner is not there"))?;
        tracing::info!("{} ({}) claimed ownership", member.name, &member.id[..8]);
    }
    Ok(Admitted {
        member,
        counted,
        claimed: claims_ownership,
    })
}

/// What a `ready` says that does not depend on whom it is for, read once
/// and told to as many as there are. Lives for one operation inside the
/// turn, so nothing can change under it.
struct Common {
    lists: db::Lists,
    members: Vec<Member>,
    /// `members` as JSON.
    json: Box<serde_json::value::RawValue>,
    server: ServerInfo,
    groups: Vec<Group>,
    slots: SoundSlots,
    sounds: Vec<Sound>,
    cases_group: Option<String>,
}

impl Common {
    fn read(app: &App) -> Result<Self> {
        let members = app.members()?;
        Ok(Self {
            json: serde_json::value::to_raw_value(&members)?,
            members,
            lists: app.db.lists(None)?,
            server: app.server_info(),
            groups: app.db.groups()?,
            slots: sound_slots(app)?,
            sounds: app.db.sounds()?,
            cases_group: app.cases_group()?,
        })
    }
}

/// Everything a client needs to show the server, as `me` may see it, and
/// the names of the people `me` has a conversation with who are not members
/// anymore. `ready` lists members only, so without these the conversation
/// would show a bare key. Only these peers are named, never all former
/// members. `devices`: for a connection that said which device it is, and
/// so knows of encrypted channels.
fn ready_for(
    app: &App,
    all: &Common,
    me: &Member,
    devices: bool,
) -> Result<(ServerMsg, Option<ServerMsg>)> {
    let guest = app.is_guest(me);
    let mut channels = app.db.channels(&me.id, app.floor(me))?;
    channels.retain(|c| (devices || !is_enc_channel(&c.id)) && sees(&all.lists, me, &c.id));
    for c in &mut channels {
        c.can = all_listed(&all.lists, me, &c.id);
        // What was written is for whoever is in it, from when they came.
        if is_enc_channel(&c.id) {
            let inside = !c.can.is_empty();
            if !inside || c.last_seq <= app.db.mls_floor(&c.id, &me.id)? {
                c.last_seq = 0;
            }
            c.read_seq = c.read_seq.filter(|_| inside);
        }
        c.restricted = restricted(&all.lists, &c.id);
        c.guests = open_to_guests(&all.lists, &c.id);
    }
    let mut prefs = app.db.notify_prefs(&me.id)?;
    prefs.retain(|scope, _| devices || !is_enc_channel(scope));
    let dms = app.db.dms(&me.id)?;
    let peers: Vec<String> = dms.iter().map(|dm| dm.peer.clone()).collect();
    let mut members = app.db.user_names(&peers)?;
    members.retain(|m| m.gone);
    let names = (!members.is_empty()).then_some(ServerMsg::Members { members });
    let ready = ServerMsg::Ready {
        file_key: app.file_key(&me.id),
        storage: if me.role >= Role::Admin {
            Some(Storage {
                used: app.db.storage_used()?,
                // Decimal, as the upload check counts it.
                quota: i64::try_from(app.cfg.storage_quota_gb.saturating_mul(1_000 * MB))
                    .unwrap_or(i64::MAX),
            })
        } else {
            None
        },
        me: me.clone(),
        server: all.server.clone(),
        channels,
        members: all.json.clone(),
        voice: app.voice_states(me, &all.lists),
        prefs,
        // A guest is told of the groups they are in, and of no other.
        groups: all
            .groups
            .iter()
            .filter(|g| !guest || me.groups.contains(&g.id))
            .cloned()
            .collect(),
        dms,
        blocked: app.db.blocked_by(&me.id)?,
        dm_open: app.db.dm_open(&me.id)?,
        soundboard: Soundboard {
            slots: all.slots,
            sounds: all
                .sounds
                .iter()
                .filter(|s| !guest && s.role <= me.role)
                .cloned()
                .collect(),
        },
        cases: app.db.case_state(&me.id, today())?,
        cases_group: all.cases_group.clone().filter(|_| !guest),
        call: app.voice_call(&me.id),
    };
    Ok((ready, names))
}

/// What someone may see or do has changed (a role, a group, an access
/// list, a channel): they are simply told everything again, and clients
/// rebuild from it as they do after connecting. `user`: only them.
// ponytail: a whole `ready` to every online session per change; send a
// diff if a server ever has thousands online.
fn resync(app: &App, user: Option<&str>) -> Result<()> {
    resync_who(app, |id| user.is_none_or(|user| user == id))
}

/// The same, for those `who` picks.
fn resync_who(app: &App, who: impl Fn(&str) -> bool) -> Result<()> {
    // One user whose `ready` cannot be read must not keep the others from
    // theirs, nor voice and tables from what the database now says (R04-7):
    // the first error is returned after all that.
    let mut failed = None;
    match Common::read(app) {
        Ok(all) => {
            let told = all.members.iter().filter(|m| m.online && who(&m.id));
            let kinds = told.flat_map(|me| [(me, false), (me, true)]);
            for (me, devices) in kinds.filter(|(me, d)| app.has_sessions(&me.id, *d)) {
                match ready_for(app, &all, me, devices) {
                    Ok((ready, names)) => {
                        app.send_to_devices(&me.id, devices, &ready);
                        if let Some(names) = names {
                            app.send_to_devices(&me.id, devices, &names);
                        }
                    }
                    Err(e) => {
                        failed.get_or_insert(e);
                    }
                }
            }
        }
        Err(e) => failed = Some(e),
    }
    app.voice_reconcile();
    app.tables_reconcile();
    app.guests_reconcile();
    failed.map_or(Ok(()), Err)
}

struct Conn {
    app: Arc<App>,
    session: SessionId,
    user: String,
    /// The member's budgets, shared with their other connections.
    budgets: Arc<Budgets>,
}

impl Conn {
    async fn run(&self, stream: &mut Stream) {
        let app = &self.app;
        while let Some(incoming) = next_frame(stream).await {
            self.budgets.requests.acquire().await;
            let result = match incoming {
                Incoming::Other => continue,
                Incoming::Msg(msg) => {
                    // Writing and joining voice show that someone is there;
                    // for everything quieter the client says so itself.
                    if matches!(
                        msg,
                        ClientMsg::Active
                            | ClientMsg::Send { .. }
                            | ClientMsg::Eph { .. }
                            | ClientMsg::VoiceJoin { .. }
                    ) {
                        app.touch(self.session);
                    }
                    let _mine = self.budgets.line.lock().await;
                    let _turn = app.turn().await;
                    self.dispatch(msg)
                }
                Incoming::Malformed(e) => Err(malformed(&e)),
            };
            if let Err(reject) = result {
                app.send_to(self.session, &reject.into_msg());
            }
        }
    }

    /// Before anything large is put together for this connection: within
    /// the budget for it, and not while much of what was sent before still
    /// lies unread. A client that asks and never reads would otherwise have
    /// megabytes kept for it with every request, on each of its
    /// connections.
    fn read(&self) -> Reply {
        self.limit(&self.budgets.reads)?;
        if self.app.backlog_of(self.session) > MAX_UNREAD_TO_ASK {
            return Err(Reject::new(
                "rate_limited",
                "Read what you were sent before asking for more.",
            ));
        }
        Ok(())
    }

    fn limit(&self, bucket: &TokenBucket) -> Reply {
        if bucket.take() {
            Ok(())
        } else {
            Err(Reject::new("rate_limited", "Slow down a little."))
        }
    }

    /// Whether `me` may show others a screen or their camera in the call
    /// they are in now. Nothing a silenced member sends is passed on: it
    /// would be announced to everyone and shown to nobody.
    fn may_show(&self, me: &Member) -> Reply {
        active(me)?;
        let app = &self.app;
        match app.voice_channel_of(&self.user) {
            Some(channel)
                if !app.allowed(me, Perm::Share, &channel)
                    || !app.allowed(me, Perm::Speak, &channel)
                    || app.voice_silenced(&self.user) =>
            {
                Err(Reject::forbidden())
            }
            _ => Ok(()),
        }
    }

    fn show(
        &self,
        me: &Member,
        video: Video,
        audio: bool,
        title: Option<String>,
        layers: Option<Layers>,
    ) -> Reply {
        self.may_show(me)?;
        let possible = layers::possible(video);
        if layers.is_some_and(|l| l.iter().any(|layer| !possible.has(layer))) {
            return Err(Reject::bad("A screen has no such size."));
        }
        match self
            .app
            .show(self.session, video, true, audio, title, layers)
        {
            Asked::Done => Ok(()),
            Asked::Nowhere => Err(Reject::bad("Join a voice channel first.")),
            Asked::Full => Err(Reject::new(
                "full",
                "As many screens and cameras as this server allows are shown in this channel already.",
            )),
        }
    }

    fn watch(&self, user: &str, video: Video, on: bool, layer: Option<Layer>) -> Reply {
        self.limit(&self.budgets.voice_signal)?;
        let layer = layer.unwrap_or(Layer::High);
        match self.app.watch(self.session, user, video, on, layer) {
            Asked::Full => Err(Reject::new(
                "full",
                format!("You can watch {MAX_WATCHED} screens and cameras at once."),
            )),
            // Unwatching someone who already left is not an error.
            Asked::Nowhere if on => Err(Reject::not_found(match video {
                Video::Screen => "Screen",
                Video::Camera => "Camera",
            })),
            _ => Ok(()),
        }
    }

    /// A channel in which `me` may do `perm`, asked for as a place to talk
    /// in (`Text`) or as a room to be in (`Voice`). One that exists but is
    /// not theirs to see looks the same as one that does not.
    /// Every channel can be written in: a direct-message conversation and
    /// a voice channel count as text channels, and everything that works
    /// in one works in them. Only a voice channel can be joined.
    fn channel(&self, me: &Member, id: &str, kind: ChannelKind, perm: Perm) -> Reply<Channel> {
        match self.find(id)? {
            Some(c)
                if (kind == ChannelKind::Text || c.kind == ChannelKind::Voice)
                    && self.app.can(me, perm, &c) =>
            {
                Ok(c)
            }
            _ => Err(Reject::not_found("Channel")),
        }
    }

    /// The channel `id`, if this connection is told of it at all: one that
    /// did not say which device it is knows of no encrypted channel.
    fn find(&self, id: &str) -> Reply<Option<Channel>> {
        if is_enc_channel(id) && self.app.device_of(self.session).is_none() {
            return Ok(None);
        }
        Ok(self.app.db.channel(id)?)
    }

    /// Refuses what there is not in an encrypted channel, or not yet.
    fn not_encrypted(&self, channel: &str) -> Reply {
        match is_enc_channel(channel) {
            true => Err(Reject::new(
                "encrypted",
                "That is not possible in an encrypted channel.",
            )),
            false => Ok(()),
        }
    }

    /// Refuses a guest.
    fn no_guest(&self, me: &Member) -> Reply {
        match self.app.is_guest(me) {
            true => Err(Reject::guest()),
            false => Ok(()),
        }
    }

    /// The message `id` of `channel`, which is one `me` may see. One from
    /// before a guest came is to them like one that is not there.
    fn message(&self, me: &Member, channel: &Channel, id: &str) -> Reply<db::MessageRef> {
        let floor = self.floor(me, channel)?;
        match self.app.db.message_ref(id)? {
            Some(message) if message.channel == channel.id && message.seq > floor => Ok(message),
            _ => Err(Reject::not_found("Message")),
        }
    }

    /// Up to where the messages of `channel` do not exist for `me`.
    fn floor(&self, me: &Member, channel: &Channel) -> Reply<i64> {
        match channel.kind {
            ChannelKind::Dm => Ok(0),
            _ if is_enc_channel(&channel.id) => {
                let came = self.app.db.mls_floor(&channel.id, &me.id)?;
                Ok(came.max(self.app.floor(me)))
            }
            ChannelKind::Text | ChannelKind::Voice => Ok(self.app.floor(me)),
        }
    }

    /// A channel whose files `me` may manage: a text channel, or a voice
    /// channel, which is written in like one. Anything else, a
    /// conversation included, is simply not theirs.
    fn files_channel(&self, me: &Member, id: &str) -> Reply<Channel> {
        match self.find(id)? {
            Some(c) if c.kind != ChannelKind::Dm && self.app.can(me, Perm::ManageMessages, &c) => {
                Ok(c)
            }
            _ => Err(Reject::forbidden()),
        }
    }

    /// The file `file` if `me` may change it and it is still at `place`
    /// (folder and name as one string). Follows the rule of deleting a
    /// message: not a file of someone of the same or a higher rank, except
    /// one's own; someone who is no longer a member ranks lowest.
    fn managed_file(&self, me: &Member, file: &str, place: &str) -> Reply<FileEntry> {
        let entry = self
            .app
            .db
            .file(file)?
            .ok_or_else(|| Reject::not_found("File"))?;
        // A file in a channel one may not see is refused like one that is
        // not there.
        let seen = self
            .find(&entry.channel)?
            .is_some_and(|c| self.app.can(me, Perm::View, &c));
        if !seen {
            return Err(Reject::not_found("File"));
        }
        // Nor is one from before a guest came; and they manage none.
        if self.app.is_guest(me) {
            return Err(Reject::not_found("File"));
        }
        self.files_channel(me, &entry.channel)?;
        if entry.uploader != me.id {
            let role = self
                .app
                .db
                .user(&entry.uploader)?
                .map_or(Role::Member, |u| u.role);
            if role > me.role || (me.role >= Role::Mod && role == me.role) {
                return Err(Reject::forbidden());
            }
        }
        let at = if entry.folder == "/" {
            format!("/{}", entry.name)
        } else {
            format!("{}/{}", entry.folder, entry.name)
        };
        if at != place {
            return Err(Reject::bad(
                "The file was moved or renamed by someone else in the meantime.",
            ));
        }
        Ok(entry)
    }

    /// Tells the channel what attachments the file's message has now.
    fn file_changed(&self, entry: &FileEntry) -> Reply {
        Ok(self.app.file_changed(&entry.channel, &entry.msg)?)
    }

    /// A channel admins manage. Conversations are not among them.
    fn managed(&self, id: &str) -> Reply<Channel> {
        match self.find(id)? {
            Some(c) if c.kind != ChannelKind::Dm => Ok(c),
            _ => Err(Reject::not_found("Channel")),
        }
    }

    /// The other side of a conversation, if `channel` is one, and only if
    /// they still take what is sent to them there: a message, and just as
    /// much an edit of an old one or a reaction, which reach them the same.
    fn dm_reachable(&self, channel: &str) -> Reply<Option<String>> {
        let app = &self.app;
        let peer = self.dm_peer(channel)?;
        if let Some(peer) = &peer {
            if app.db.user(peer)?.is_none() {
                return Err(Reject::new(
                    "blocked",
                    "This person is no longer a member of this server.",
                ));
            }
            // Not told why: a block is the blocker's own business.
            if app.db.blocked_by(peer)?.contains(&self.user) {
                return Err(Reject::new("blocked", "This message cannot be delivered."));
            }
        }
        Ok(peer)
    }

    /// Whoever of the two in a conversation is not `me`.
    fn dm_peer(&self, channel: &str) -> Reply<Option<String>> {
        let two = self.app.db.dm_members(channel)?;
        Ok(two.into_iter().find(|user| user != &self.user))
    }

    /// A statement that this member has a client that opens sealed messages.
    /// It is what others go by when they write to them, so one timed out
    /// may make it too: it is about reading.
    fn dm_key(&self, key: DmKey) -> Reply {
        let app = &self.app;
        self.limit(&self.budgets.dm_key)?;
        if key.enc != DM_ENC {
            return Err(Reject::bad("This server knows no such form of sealing."));
        }
        check_ts(key.ts)?;
        // One from the future could never be replaced.
        if key.ts > db::now_ms().saturating_add(ephemeral::CLOCK_SLACK_MS) {
            return Err(Reject::bad("Your clock is too far ahead."));
        }
        let payload = auth::dm_key_payload(app.key.id(), key.enc, key.ts);
        if !auth::verify(&self.user, &payload, &key.sig) {
            return Err(Reject::new("bad_signature", "Signature check failed."));
        }
        // One that is no newer than the one there is changes nothing.
        if app.db.set_dm_key(&self.user, &key)? {
            self.broadcast_member(&self.user)?;
        }
        Ok(())
    }

    fn send_dm_settings(&self) -> Reply {
        let app = &self.app;
        app.send_to_user(
            &self.user,
            &ServerMsg::DmSettings {
                blocked: app.db.blocked_by(&self.user)?,
                dm_open: app.db.dm_open(&self.user)?,
            },
        );
        Ok(())
    }

    fn dispatch(&self, msg: ClientMsg) -> Reply {
        let app = &self.app;
        // Checked for every request: someone who left or was removed can do
        // nothing more on a connection that is still open. It should not be
        // open at all (it can be, if they were removed in the instant they
        // connected), so it is ended, and hears nothing more either.
        let Some(me) = app.db.user(&self.user)? else {
            let gone = Reject::new("forbidden", "You are no longer a member.").into_msg();
            app.close_user(&self.user, Some(&gone));
            return Ok(());
        };
        match msg {
            ClientMsg::Hello { .. } | ClientMsg::Auth { .. } => {
                Err(Reject::bad("Already authenticated."))
            }

            ClientMsg::Send {
                channel,
                id,
                ts,
                content,
                meta,
                sig,
            } => self
                .send_message(&me, &channel, &id, ts, &content, meta.as_deref(), &sig)
                .map_err(|r| r.with_ref(&id)),

            ClientMsg::FileBegin {
                id,
                channel,
                size,
                sha256,
            } => self
                .file_begin(&me, &id, &channel, size, &sha256)
                .map_err(|r| r.with_ref(&id)),

            ClientMsg::FileCancel { id } => {
                app.tickets.cancel(&app.files, &self.user, &id);
                Ok(())
            }

            ClientMsg::Eph {
                channel,
                id,
                ts,
                ttl,
                content,
                meta,
                sig,
            } => self
                .eph_send(&me, &channel, &id, ts, ttl, &content, meta.as_deref(), &sig)
                .map_err(|r| r.with_ref(&id)),

            ClientMsg::EphPiece { id, file, at, data } => self
                .eph_piece(&me, &id, file, at, data)
                .map_err(|r| r.with_ref(&id)),

            ClientMsg::EphCancel { id } => {
                // Someone else's, or one that is over: nothing to do.
                if app
                    .relays
                    .with(&id, |t| t.user == self.user)
                    .unwrap_or(false)
                    && let Some(t) = app.relays.remove(&id)
                {
                    app.eph_end(&id, &t, "gone");
                }
                Ok(())
            }

            ClientMsg::Act {
                id,
                ts,
                act,
                sig,
                state,
            } => self
                .act(&me, &id, ts, &act, &sig, state)
                .map_err(|r| r.with_ref(&id)),

            ClientMsg::Mls(request) => self.mls(&me, *request),

            ClientMsg::Delete {
                channel,
                id,
                ts,
                sig,
            } => self
                .delete_message(&me, &channel, &id, ts, &sig)
                .map_err(|r| r.with_ref(&id)),

            // Moderators see all of them, everyone else those they made.
            ClientMsg::InviteList => {
                self.read()?;
                let by = (me.role < Role::Mod).then_some(&*me.id);
                let invites = app.db.invites(by)?;
                app.send_to(self.session, &ServerMsg::Invites { invites });
                Ok(())
            }

            ClientMsg::BansGet => {
                require(&me, Role::Mod)?;
                self.read()?;
                let bans = app.db.bans()?;
                app.send_to(self.session, &ServerMsg::Bans { bans });
                Ok(())
            }

            ClientMsg::AuditGet { before, limit } => {
                require(&me, Role::Mod)?;
                self.read()?;
                let limit = limit.unwrap_or(HISTORY_PAGE).clamp(1, 100);
                // Admins see every channel and so every entry. A moderator
                // is shown what was done to people, and deletions in the
                // channels they can see: the log must not tell them of
                // channels, lists and files their access keeps from them.
                let all = me.role >= Role::Admin;
                // Nor a connection of encrypted ones, if it knows of none.
                let knows = app.device_of(self.session).is_some();
                let mut seen = std::collections::HashSet::new();
                if !all {
                    for c in app.db.channels(&me.id, 0)? {
                        if app.can(&me, Perm::View, &c) {
                            seen.insert(c.id);
                        }
                    }
                }
                let shown = |entry: &AuditEntry| {
                    (knows || !entry.scope.as_deref().is_some_and(is_enc_channel))
                        && (all || audit_shown(entry, &seen))
                };
                let (entries, next) = app.db.audit_log(before, limit, shown)?;
                let more = next.is_some();
                app.send_to(
                    self.session,
                    &ServerMsg::Audit {
                        entries,
                        more,
                        next,
                    },
                );
                Ok(())
            }

            ClientMsg::MemberInfo { user } => {
                require(&me, Role::Mod)?;
                if !auth::is_hex(&user, 64) {
                    return Err(Reject::not_found("Member"));
                }
                self.read()?;
                let info = app
                    .db
                    .member_info(&user)?
                    .ok_or_else(|| Reject::not_found("Member"))?;
                app.send_to(self.session, &ServerMsg::MemberInfo { info });
                Ok(())
            }

            ClientMsg::Active => Ok(()),

            ClientMsg::PresenceGet { user } => {
                if !auth::is_hex(&user, 64) {
                    return Err(Reject::not_found("Member"));
                }
                if user != self.user {
                    self.no_guest(&me)?;
                }
                self.read()?;
                let joined_at = app
                    .db
                    .joined_at(&user)?
                    .ok_or_else(|| Reject::not_found("Member"))?;
                let mut presence = app.presence(&user, joined_at);
                // Where someone sits in voice is told only to who may see
                // that channel, and so is how their connection to it fares.
                let hidden = app
                    .voice_channel_of(&user)
                    .is_some_and(|channel| !app.allowed(&me, Perm::View, &channel));
                if hidden {
                    presence.voice = None;
                }
                app.send_to(self.session, &ServerMsg::Presence { presence });
                Ok(())
            }

            ClientMsg::SetAvatar { data } => {
                self.limit(&self.budgets.profile)?;
                active(&me)?;
                // A picture is an upload; taking one away is not.
                if data.is_some() {
                    self.no_guest(&me)?;
                    if me.bot {
                        return Err(Reject::bad("A bot has no picture of its own."));
                    }
                }
                let image = data.as_deref().map(check_image).transpose()?;
                let image = image
                    .as_ref()
                    .map(|(hash, mime, data)| (&**hash, *mime, &**data));
                // The picture they have already: nothing to tell anyone.
                if image.map(|(hash, _, _)| hash) == me.avatar.as_deref() {
                    return Ok(());
                }
                app.db.set_avatar(&self.user, image)?;
                self.broadcast_member(&self.user)
            }

            ClientMsg::SetCard { data } => {
                self.limit(&self.budgets.profile)?;
                active(&me)?;
                if data.is_some() {
                    self.no_guest(&me)?;
                }
                let image = data.as_deref().map(check_card).transpose()?;
                let image = image
                    .as_ref()
                    .map(|(hash, mime, data)| (&**hash, *mime, &**data));
                // The picture they have already: nothing is written and
                // nobody is told.
                if app.db.set_card(&self.user, image)? {
                    self.broadcast_member(&self.user)?;
                }
                Ok(())
            }

            // Whatever refuses it names the request, so that the one who
            // asked knows it was this that was refused and nothing else.
            ClientMsg::CaseOpen => (|| -> Reply {
                self.limit(&self.budgets.cases)?;
                active(&me)?;
                self.cases_on()?;
                // Rolled here, from the system's generator, before the
                // database is asked whether there is a case: nothing the
                // client sent, and nothing it could have seen, goes in.
                let id = auth::random_hex::<8>();
                match app.db.open_case(&self.user, &id, crate::cases::roll())? {
                    db::Opened::Item(item) => {
                        // What was in it, to the one that asked; that
                        // there is a new item, to every device of theirs.
                        let opened = ServerMsg::CaseOpened { item: item.clone() };
                        app.send_to(self.session, &opened);
                        app.tell_cases(&self.user, today(), CaseChange::Add(item));
                        Ok(())
                    }
                    db::Opened::NoCase => Err(Reject::new("no_case", "You have no case to open.")),
                    db::Opened::Full => Err(Reject::new(
                        "full",
                        "You hold as many items as one can. Throw one away first.",
                    )),
                }
            })()
            .map_err(|r: Reject| r.with_ref("case_open")),

            ClientMsg::CaseWear { id } => {
                self.limit(&self.budgets.cases)?;
                active(&me)?;
                // Someone else's item and one that is not there are
                // refused alike.
                if id.as_deref().is_some_and(|id| !auth::is_hex(id, 16)) {
                    return Err(Reject::not_found("Item"));
                }
                match app.db.wear(&self.user, id.as_deref())? {
                    None => Err(Reject::not_found("Item")),
                    // What they wear already: nobody is told.
                    Some(false) => Ok(()),
                    Some(true) => {
                        self.broadcast_member(&self.user)?;
                        app.tell_cases(&self.user, today(), CaseChange::Worn);
                        Ok(())
                    }
                }
            }

            ClientMsg::CaseDrop { id } => {
                self.limit(&self.budgets.cases)?;
                active(&me)?;
                if !auth::is_hex(&id, 16) {
                    return Err(Reject::not_found("Item"));
                }
                match app.db.drop_item(&self.user, &id)? {
                    None => Err(Reject::not_found("Item")),
                    // A row that was no item: nobody was shown it, on a
                    // shelf or on a card, so nobody is told it is gone.
                    Some(db::Dropped { shown: false, .. }) => Ok(()),
                    Some(db::Dropped { worn, .. }) => {
                        // Everyone saw it on the card; nobody else knew of
                        // an item that was only held.
                        if worn {
                            self.broadcast_member(&self.user)?;
                        }
                        app.tell_cases(&self.user, today(), CaseChange::Drop(id));
                        Ok(())
                    }
                }
            }

            // As with opening, whatever refuses it names the request.
            ClientMsg::CaseCraft { ids } => (|| -> Reply {
                self.limit(&self.budgets.cases)?;
                active(&me)?;
                self.cases_on()?;
                let takes = crate::cases::CRAFT;
                if ids.len() != takes {
                    return Err(Reject::bad(format!("It takes exactly {takes} items.")));
                }
                // What can be no item's id is refused like one that is
                // not there, or is someone else's.
                if ids.iter().any(|id| !auth::is_hex(id, 16)) {
                    return Err(Reject::not_found("Item"));
                }
                if ids.iter().collect::<std::collections::HashSet<_>>().len() != takes {
                    return Err(Reject::bad("An item counts once."));
                }
                let new = auth::random_hex::<8>();
                match app
                    .db
                    .fuse_items(&self.user, &ids, &new, crate::cases::roll_of)?
                {
                    db::Fused::Item(item) => {
                        // What came of it, to the one that asked; to every
                        // device of theirs what changed, one item to a
                        // frame: that is all a frame says, also to a
                        // client that knows nothing of fusing.
                        let made = ServerMsg::CaseCrafted { item: item.clone() };
                        app.send_to(self.session, &made);
                        let mut ids = ids;
                        let last = ids.pop();
                        for id in ids {
                            app.tell_cases(&self.user, today(), CaseChange::Drop(id));
                        }
                        if let Some(last) = last {
                            app.tell_cases(&self.user, today(), CaseChange::Fused(last, item));
                        }
                        Ok(())
                    }
                    db::Fused::Missing => Err(Reject::not_found("Item")),
                    db::Fused::Worn => Err(Reject::new(
                        "worn",
                        "You wear one of them. Take it off your card first.",
                    )),
                    db::Fused::Mixed => Err(Reject::bad("They are not all of one tier.")),
                    db::Fused::Top => Err(Reject::bad("There is no tier above theirs.")),
                }
            })()
            .map_err(|r: Reject| r.with_ref("case_craft")),

            ClientMsg::SoundAdd {
                name,
                color,
                role,
                data,
            } => {
                require(&me, Role::Admin)?;
                active(&me)?;
                // Filling a board is many uploads in a row.
                self.limit(&self.budgets.actions)?;
                let (name, role) = check_sound(&name, color.as_deref(), role)?;
                let (file, mime, data) = check_sound_file(&data)?;
                let sound = Sound {
                    id: auth::random_hex::<8>(),
                    name,
                    color,
                    role,
                    file,
                };
                let full = || Reject::bad(format!("The soundboard is full ({MAX_SOUNDS} sounds)."));
                if app.db.sounds()?.len() >= MAX_SOUNDS {
                    return Err(full());
                }
                let act = serde_json::json!({
                    "k": "sound_add", "id": sound.id, "name": sound.name,
                    "color": sound.color, "role": sound.role, "file": sound.file,
                });
                let added = self
                    .server_change(act, |tx| db::add_sound(tx, &sound, mime, &data, MAX_SOUNDS))?;
                if !added {
                    return Err(full());
                }
                resync(app, None)?;
                Ok(())
            }

            ClientMsg::SoundUpdate {
                id,
                name,
                color,
                role,
            } => {
                require(&me, Role::Admin)?;
                active(&me)?;
                // Each change tells everyone everything again.
                self.limit(&self.budgets.actions)?;
                let (name, role) = check_sound(&name, color.as_deref(), role)?;
                let sounds = app.db.sounds()?;
                let Some(sound) = sounds.iter().find(|s| s.id == id) else {
                    return Err(Reject::not_found("Sound"));
                };
                // The sound as it is: nothing is written, logged or told.
                if sound.name == name && sound.color == color && sound.role == role {
                    return Ok(());
                }
                let act = serde_json::json!({
                    "k": "sound_update", "id": id, "name": name, "color": color, "role": role,
                });
                self.server_change(act, |tx| {
                    db::update_sound(tx, &id, &name, color.as_deref(), role)
                })?;
                resync(app, None)?;
                Ok(())
            }

            ClientMsg::SoundDelete { id } => {
                require(&me, Role::Admin)?;
                active(&me)?;
                self.limit(&self.budgets.actions)?;
                if !app.db.sounds()?.iter().any(|s| s.id == id) {
                    return Err(Reject::not_found("Sound"));
                }
                let act = serde_json::json!({"k": "sound_delete", "id": id});
                self.server_change(act, |tx| db::delete_sound(tx, &id))?;
                resync(app, None)?;
                Ok(())
            }

            ClientMsg::SoundSlots {
                member,
                moderator,
                admin,
            } => {
                require(&me, Role::Owner)?;
                active(&me)?;
                if [member, moderator, admin]
                    .iter()
                    .any(|n| *n > MAX_SOUND_SLOTS)
                {
                    return Err(Reject::bad(format!(
                        "At most {MAX_SOUND_SLOTS} sounds a role."
                    )));
                }
                self.limit(&self.budgets.actions)?;
                let slots = SoundSlots {
                    member,
                    moderator,
                    admin,
                };
                if slots == sound_slots(app)? {
                    return Ok(());
                }
                let act = serde_json::json!({
                    "k": "sound_slots", "member": member, "mod": moderator, "admin": admin,
                });
                self.server_change(act, |tx| {
                    db::set_meta(tx, "sound_slots", &format!("{member},{moderator},{admin}"))
                })?;
                resync(app, None)?;
                Ok(())
            }

            ClientMsg::SetIcon { data } => {
                require(&me, Role::Owner)?;
                active(&me)?;
                self.limit(&self.budgets.profile)?;
                let image = data.as_deref().map(check_image).transpose()?;
                let hash = image.as_ref().map(|(hash, _, _)| hash.clone());
                if hash == app.server_info().icon {
                    return Ok(());
                }
                let image = image
                    .as_ref()
                    .map(|(hash, mime, data)| (&**hash, *mime, &**data));
                // The picture the server has already: nothing is written,
                // logged or told.
                if app.db.meta("icon")? == hash {
                    return Ok(());
                }
                let act = serde_json::json!({"k": "icon", "hash": hash});
                self.server_change(act, |tx| db::set_icon(tx, image))?;
                app.icon_changed(hash);
                Ok(())
            }

            ClientMsg::MembersGet { ids } => {
                if ids.len() > MAX_MEMBERS_GET {
                    return Err(Reject::bad("Too many ids."));
                }
                self.read()?;
                // Each id is looked up once, however often it is asked for.
                let mut seen = std::collections::HashSet::new();
                let ids: Vec<String> = ids
                    .into_iter()
                    .filter(|id| auth::is_hex(id, 64) && seen.insert(id.clone()))
                    .collect();
                let members = app.db.user_names(&ids)?;
                app.send_to(self.session, &ServerMsg::Members { members });
                Ok(())
            }

            ClientMsg::History {
                channel,
                before,
                after,
                around,
                limit,
            } => {
                self.read()?;
                let of = self.channel(&me, &channel, ChannelKind::Text, Perm::View)?;
                let floor = self.floor(&me, &of)?;
                let limit = limit.unwrap_or(HISTORY_PAGE).clamp(1, HISTORY_PAGE);
                let page = match (around, after, before) {
                    (Some(id), _, _) if !valid_id(&id) => {
                        return Err(Reject::not_found("Message").with_ref(&id));
                    }
                    (Some(id), _, _) => match self.message(&me, &of, &id) {
                        Ok(target) => Page::Around(target.seq),
                        Err(refused) => return Err(refused.with_ref(&id)),
                    },
                    (None, Some(seq), _) => Page::After(seq),
                    (None, None, Some(seq)) => Page::Before(seq),
                    (None, None, None) => Page::Newest,
                };
                let (messages, more, more_after) =
                    app.db.history(&channel, page, limit, &self.user, floor)?;
                app.send_to(
                    self.session,
                    &ServerMsg::History {
                        channel,
                        messages,
                        more,
                        more_after,
                    },
                );
                Ok(())
            }

            ClientMsg::MessagesGet { channel, ids } => {
                self.read()?;
                let of = self.channel(&me, &channel, ChannelKind::Text, Perm::View)?;
                if ids.len() > MAX_MESSAGES_GET {
                    return Err(Reject::bad("Too many ids."));
                }
                // What is no id names nothing, and is not sent back as `gone`.
                let ids: Vec<String> = ids.into_iter().filter(|id| valid_id(id)).collect();
                let (messages, gone) =
                    app.db
                        .messages_by_ids(&channel, &ids, &self.user, self.floor(&me, &of)?)?;
                app.send_to(
                    self.session,
                    &ServerMsg::Messages {
                        channel,
                        messages,
                        gone,
                    },
                );
                Ok(())
            }

            ClientMsg::Edit {
                channel,
                id,
                ts,
                content,
                meta,
                sig,
            } => self
                .edit_message(&me, &channel, &id, ts, &content, meta.as_deref(), &sig)
                .map_err(|r| r.with_ref(&id)),

            ClientMsg::React {
                channel,
                id,
                emoji,
                on,
                ts,
                sig,
            } => self
                .react(&me, &channel, &id, &emoji, on, ts, &sig)
                .map_err(|r| r.with_ref(&id)),

            ClientMsg::DmOpen { user } => {
                active(&me)?;
                if user == self.user || app.db.user(&user)?.is_none() {
                    return Err(Reject::not_found("Member"));
                }
                let channel = auth::dm_channel_id(app.key.id(), &self.user, &user);
                if app.dm(&me, &channel)?.is_none() {
                    // Guests answer; they do not begin.
                    self.no_guest(&me)?;
                    // A new conversation: only if they take them, and not
                    // with the whole member list in one go.
                    let unwanted =
                        !app.db.dm_open(&user)? || app.db.blocked_by(&user)?.contains(&self.user);
                    if unwanted {
                        return Err(Reject::new(
                            "blocked",
                            "This person does not take direct messages.",
                        ));
                    }
                    self.limit(&self.budgets.new_dms)?;
                    app.db.open_dm(&channel, &self.user, &user, MAX_EMPTY_DMS)?;
                }
                if let Some(dm) = app.db.dm(&channel, &self.user)? {
                    app.send_to(self.session, &ServerMsg::Dm { dm });
                }
                Ok(())
            }

            ClientMsg::Block { user, on } => {
                self.limit(&self.budgets.prefs)?;
                if user == self.user || !auth::is_hex(&user, 64) {
                    return Err(Reject::bad("Invalid user id."));
                }
                // The list is sent whole with every `ready`.
                if on {
                    let blocked = app.db.blocked_by(&self.user)?;
                    if blocked.len() >= MAX_BLOCKS && !blocked.contains(&user) {
                        return Err(Reject::bad(format!(
                            "You can block at most {MAX_BLOCKS} people."
                        )));
                    }
                }
                // As it stands already: nobody is told, not even the
                // member's other devices.
                if app.db.set_block(&self.user, &user, on)? {
                    self.send_dm_settings()?;
                }
                Ok(())
            }

            ClientMsg::Poke {
                to,
                id,
                ts,
                text,
                sig,
            } => self
                .poke(&me, &to, &id, ts, &text, &sig)
                .map_err(|r| r.with_ref(&id)),

            ClientMsg::DmPolicy { allow } => {
                self.limit(&self.budgets.prefs)?;
                let open = match allow.as_str() {
                    "everyone" => true,
                    "nobody" => false,
                    _ => {
                        return Err(Reject::bad(
                            "Direct messages are open to everyone or nobody.",
                        ));
                    }
                };
                if app.db.set_dm_open(&self.user, open)? {
                    self.send_dm_settings()?;
                }
                Ok(())
            }

            ClientMsg::DmArchive { channel, on, seq } => {
                self.limit(&self.budgets.prefs)?;
                // Whether it is theirs is read from the database. Anything
                // else, a channel or nothing at all, is not there for them.
                if !auth::is_hex(&channel, auth::DM_CHANNEL_ID_LEN)
                    || app.dm(&me, &channel)?.is_none()
                {
                    return Err(Reject::not_found("Channel"));
                }
                // Whatever number is named, the mark ends at the newest
                // message of the conversation. Only a change is told, and
                // only to the member's own connections.
                let upto = on.then(|| seq.unwrap_or(i64::MAX));
                if app.db.set_dm_archived(&channel, &self.user, upto)?
                    && let Some(dm) = app.db.dm(&channel, &self.user)?
                {
                    app.send_to_user(&self.user, &ServerMsg::Dm { dm });
                }
                Ok(())
            }

            ClientMsg::AclGet { channel } => {
                // Whoever is on the list of an encrypted channel signs it
                // without themselves as they go, so they have to know it.
                if self.mls_channel(&me, &channel).is_err() {
                    require(&me, Role::Admin)?;
                }
                self.read()?;
                if !channel.is_empty() {
                    self.managed(&channel)?;
                }
                let lists = app.db.acl(&channel)?;
                app.send_to(self.session, &ServerMsg::Acl { channel, lists });
                Ok(())
            }

            ClientMsg::Read { channel, seq } => {
                self.read()?;
                let of = self.channel(&me, &channel, ChannelKind::Text, Perm::View)?;
                // A mark that does not move is written nowhere and told to
                // no other device; whoever asked is answered where it is.
                // Nor does it where nothing is there for a guest to read:
                // the answer would say how far it went before they came.
                let before = app.db.read_seq(&self.user, &channel)?;
                let floor = self.floor(&me, &of)?;
                if before.is_some_and(|before| seq <= before) || (floor > 0 && of.last_seq <= floor)
                {
                    let seq = before.unwrap_or_default();
                    app.send_to(self.session, &ServerMsg::Read { channel, seq });
                    return Ok(());
                }
                let (seq, _) = app.db.set_read(&self.user, &channel, seq)?;
                let mine = Some([self.user.clone()].into());
                app.broadcast_to(&channel.clone(), &mine, &ServerMsg::Read { channel, seq });
                Ok(())
            }

            ClientMsg::NotifySet { scope, level } => {
                self.limit(&self.budgets.prefs)?;
                if scope != "server" {
                    self.channel(&me, &scope, ChannelKind::Text, Perm::View)?;
                }
                if !matches!(level.as_deref(), None | Some("all" | "mentions" | "none")) {
                    return Err(Reject::bad("Unknown notification level."));
                }
                if app
                    .db
                    .set_notify_pref(&self.user, &scope, level.as_deref())?
                {
                    let mine = Some([self.user.clone()].into());
                    app.broadcast_to(&scope.clone(), &mine, &ServerMsg::Notify { scope, level });
                }
                Ok(())
            }

            // Of every channel at once: for those who see every channel.
            ClientMsg::FilesList { channel } if channel.is_empty() => {
                require(&me, Role::Admin)?;
                self.read()?;
                let (entries, more) = app.db.files_of_all(MAX_FILES_LIST)?;
                let files = ServerMsg::Files {
                    channel,
                    entries,
                    more,
                };
                app.send_to(self.session, &files);
                Ok(())
            }

            ClientMsg::FilesList { channel } => {
                self.files_channel(&me, &channel)?;
                self.not_encrypted(&channel)?;
                self.read()?;
                let entries = app.db.files_of(&channel, MAX_FILES_LIST)?;
                app.send_to(
                    self.session,
                    &ServerMsg::Files {
                        channel,
                        entries,
                        more: false,
                    },
                );
                Ok(())
            }

            ClientMsg::ReactionsGet { id } => {
                if !valid_id(&id) {
                    return Err(Reject::not_found("Message"));
                }
                self.read()?;
                let message = app
                    .db
                    .message_ref(&id)?
                    .ok_or_else(|| Reject::not_found("Message"))?;
                // A message one may not see is refused like one that is not there.
                let of = self
                    .channel(&me, &message.channel, ChannelKind::Text, Perm::View)
                    .map_err(|_| Reject::not_found("Message"))?;
                self.message(&me, &of, &id)?;
                // One more than is sent, to know whether there are more.
                let mut items = app
                    .db
                    .reactions(&id, crate::proto::MAX_REACTIONS_LISTED + 1)?;
                let more = items.len() > crate::proto::MAX_REACTIONS_LISTED;
                items.truncate(crate::proto::MAX_REACTIONS_LISTED);
                app.send_to(self.session, &ServerMsg::Reactions { id, items, more });
                Ok(())
            }

            ClientMsg::SetName { name } => {
                self.limit(&self.budgets.profile)?;
                active(&me)?;
                let name = clean_name(&name, MAX_NAME_LEN)
                    .ok_or_else(|| bad_name(&name, "Names", MAX_NAME_LEN))?;
                if name == me.name {
                    return Ok(());
                }
                app.db.set_user_name(&self.user, &name)?;
                self.broadcast_member(&self.user)
            }

            ClientMsg::DmKey { enc, ts, sig } => self
                .dm_key(DmKey { enc, ts, sig })
                .map_err(|r| r.with_ref("dm_key")),

            // The frames of clients from before `act`: the same actions,
            // unsigned, and for that reason not taken anymore.
            ClientMsg::ChannelCreate {}
            | ClientMsg::ChannelDelete {}
            | ClientMsg::ServerRename {}
            | ClientMsg::InviteCreate {}
            | ClientMsg::SetRole {} => Err(Reject::new(
                "unsupported",
                "This server takes that only as a signed action. Update your client.",
            )),

            // A refusal names what was refused: a client waiting for a
            // voice connection has to learn that none is coming.
            ClientMsg::VoiceJoin { channel, sdp, call } => {
                let sound = call.as_deref().is_none_or(schatter_proto::valid_id);
                let named = call.clone().filter(|_| sound);
                (|| {
                    self.limit(&self.budgets.voice)?;
                    active(&me)?;
                    let joined = self.channel(&me, &channel, ChannelKind::Voice, Perm::View)?;
                    if sdp.len() > 32 * 1024 {
                        return Err(Reject::bad("Offer too large."));
                    }
                    if !crate::voice::is_offer(&sdp) {
                        return Err(Reject::bad("That is not an offer."));
                    }
                    if !sound {
                        return Err(Reject::bad("A call's id is 16 to 40 letters and digits."));
                    }
                    if !app.voice_room(sdp.len()) {
                        return Err(Reject::new(
                            "rate_limited",
                            "Voice is busy. Try again shortly.",
                        ));
                    }
                    if app.voice_others(&channel, &self.user) >= MAX_VOICE_MEMBERS {
                        return Err(Reject::new("full", "This voice channel is full."));
                    }
                    let listen_only = !app.can(&me, Perm::Speak, &joined);
                    let gagged = app.db.voice_muted(&self.user)?;
                    app.voice_join(
                        self.session,
                        &self.user,
                        &channel,
                        (sdp, call),
                        listen_only,
                        gagged,
                    );
                    Ok(())
                })()
                .map_err(|mut r: Reject| {
                    r.call = named;
                    r.with_ref("voice_join")
                })
            }

            ClientMsg::VoiceSdp { sdp } => {
                // No budget of its own: only an answer to an offer the
                // engine made goes on to it (`App::voice_answer`), so there
                // are no more of them than offers. One it asked for and did
                // not get would cost the client its connection.
                // A browser's answer has about 0.7 kB for every audio line
                // and 2.5 kB for every video line there ever was; the engine
                // starts a connection over before that reaches this.
                if sdp.len() > 128 * 1024 {
                    return Err(Reject::bad("Answer too large."));
                }
                app.voice_answer(self.session, sdp);
                Ok(())
            }

            ClientMsg::VoiceLeave => {
                app.voice_leave(self.session);
                Ok(())
            }

            ClientMsg::VoiceState { muted, deafened } => {
                self.limit(&self.budgets.voice_state)?;
                app.voice_set_state(self.session, muted, deafened);
                Ok(())
            }

            ClientMsg::ScreenStart {
                audio,
                title,
                layers,
            } => (|| {
                self.limit(&self.budgets.voice)?;
                let title = clean_screen_title(title.as_deref())?;
                self.show(&me, Video::Screen, audio, title, layers)
            })()
            .map_err(|r: Reject| r.with_ref("screen_start")),

            ClientMsg::ScreenStop => {
                app.show(self.session, Video::Screen, false, false, None, None);
                Ok(())
            }

            ClientMsg::CameraStart { layers } => (|| {
                self.limit(&self.budgets.voice)?;
                self.show(&me, Video::Camera, false, None, layers)
            })()
            .map_err(|r: Reject| r.with_ref("camera_start")),

            ClientMsg::CameraStop => {
                app.show(self.session, Video::Camera, false, false, None, None);
                Ok(())
            }

            ClientMsg::CameraSnap { data } => (|| {
                self.limit(&self.budgets.stills)?;
                self.may_show(&me)?;
                let data = check_still(data)?;
                // The camera is this connection's: another device of the
                // same member, or someone who shows nothing, has none.
                if !app.camera_still(self.session, data) {
                    return Err(Reject::bad("Turn your camera on first."));
                }
                Ok(())
            })()
            .map_err(|r: Reject| r.with_ref("camera_snap")),

            ClientMsg::ScreenTitle { title } => (|| {
                self.limit(&self.budgets.screen_title)?;
                let title = clean_screen_title(title.as_deref())?;
                // Whoever may not share here now names no share either,
                // whatever was so when theirs started.
                self.may_show(&me)?;
                // The share is this connection's: another device of the
                // same member, or someone who shares nothing, has none.
                if !app.screen_title(self.session, title) {
                    return Err(Reject::bad("Share a screen first."));
                }
                Ok(())
            })()
            .map_err(|r: Reject| r.with_ref("screen_title")),

            ClientMsg::ScreenWatch { user, watch } => self.watch(&user, Video::Screen, watch, None),

            // The refusal says whose is not being watched.
            ClientMsg::Watch {
                user,
                kind,
                on,
                layer,
            } => self
                .watch(&user, kind, on, layer)
                .map_err(|r| r.with_ref(&user)),

            ClientMsg::TableJoin { id, channel } => self
                .table_join(&me, &id, &channel)
                .map_err(|r| r.with_ref(&id)),

            ClientMsg::TableLeave { id } => {
                // Off or on, getting up is always allowed; with tables off
                // there is nothing to get up from, and nobody is told.
                self.limit(&self.budgets.tables)?;
                app.table_leave(&id, &self.user);
                Ok(())
            }

            ClientMsg::TableSend { id, data } => self
                .table_send(&me, &id, &data)
                .map_err(|r| r.with_ref(&id)),
        }
    }

    /// Cases off: nothing is opened and nothing given.
    fn cases_on(&self) -> Reply {
        if self.app.cases_on() {
            Ok(())
        } else {
            Err(Reject::new("cases_off", "Cases are off on this server."))
        }
    }

    /// Tables off: said in a few words, the same for every table request.
    fn tables_on(&self) -> Reply {
        if self.app.tables_on() {
            Ok(())
        } else {
            Err(Reject::new("tables_off", "Tables are off on this server."))
        }
    }

    /// Whether `me` may take part at tables now. Who is timed out may not,
    /// and is taken off every table they sit at and told (fix-05, R19-2):
    /// a timeout committed elsewhere, or one that raced the action, ends
    /// here at the latest.
    fn active_at_tables(&self, me: &Member) -> Reply {
        active(me).inspect_err(|_| {
            self.app
                .tables_take_off(|_, _, seat| seat.user == self.user);
        })
    }

    /// Sits `me` down at table `id` in `channel`, which they must be
    /// allowed to see now. A channel that is not there and one they may
    /// not see are refused alike; an id in use in another channel is
    /// another table (fix-05, R14-1), unless `me` sits at that one.
    fn table_join(&self, me: &Member, id: &str, channel: &str) -> Reply {
        let app = &self.app;
        self.tables_on()?;
        self.limit(&self.budgets.tables)?;
        // Joining is taking part.
        self.active_at_tables(me)?;
        self.no_guest(me)?;
        if !valid_id(id) {
            return Err(Reject::bad("Invalid table id."));
        }
        let visible = self
            .find(channel)?
            .is_some_and(|c| app.can(me, Perm::View, &c));
        if !visible {
            return Err(Reject::not_found("Table"));
        }
        self.not_encrypted(channel)?;
        app.table_join(id, channel, &self.user, self.session)
            .map_err(|refused| match refused {
                crate::tables::Refused::NotFound => Reject::not_found("Table"),
                crate::tables::Refused::Full => Reject::new(
                    "full",
                    "That table is full, or you sit at as many tables as you may.",
                ),
            })
    }

    /// Passes `data` on to everyone at table `id`. Checked here, now: that
    /// tables are on, that `me` takes part and sits there, that they may
    /// still see its channel, and that `data` is what it should be.
    fn table_send(&self, me: &Member, id: &str, data: &str) -> Reply {
        let app = &self.app;
        self.tables_on()?;
        self.limit(&self.budgets.tables)?;
        self.active_at_tables(me)?;
        self.no_guest(me)?;
        let malformed = || Reject::bad("Table data is 1 to 4096 bytes, in base64.");
        // The length first: nothing longer than the most there may be is
        // decoded at all.
        if data.is_empty() || data.len() > crate::tables::MAX_DATA_BASE64 {
            return Err(malformed());
        }
        use base64::Engine as _;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(data.as_bytes())
            .map_err(|_| malformed())?;
        if bytes.is_empty() || bytes.len() > crate::tables::MAX_DATA {
            return Err(malformed());
        }
        let Some(channel) = app.table_of(id, &self.user) else {
            return Err(Reject::not_found("Table"));
        };
        // What held when they sat down may not hold now: the list of who
        // may see the channel changed since and the resync that takes them
        // off has not come yet, or the channel is gone.
        let may = self
            .find(&channel)?
            .is_some_and(|c| app.can(me, Perm::View, &c));
        if !may {
            app.tables_take_off(|table, _, seat| table == id && seat.user == self.user);
            return Err(Reject::not_found("Table"));
        }
        if !self.budgets.table_bytes.take_n(bytes.len() as f64) {
            return Err(Reject::new("rate_limited", "Slow down a little."));
        }
        // Only base64 in its one spelling decodes (padded, no stray bits),
        // so what is passed on reads the same to every client.
        app.table_send(id, &self.user, data.to_owned(), MAX_UNREAD_TO_ASK);
        Ok(())
    }

    /// Checks that `me` may upload this file now and hands out the ticket
    /// its pieces are PUT against.
    fn file_begin(&self, me: &Member, id: &str, channel: &str, size: u64, sha256: &str) -> Reply {
        let app = &self.app;
        let cfg = &app.cfg;
        if cfg.no_uploads {
            return Err(Reject::new(
                "uploads_off",
                "This server does not take uploads.",
            ));
        }
        self.limit(&self.budgets.uploads)?;
        if !valid_id(id) || !auth::is_hex(sha256, 64) {
            return Err(Reject::bad("Invalid file."));
        }
        let target = self.channel(me, channel, ChannelKind::Text, Perm::Send)?;
        self.not_encrypted(channel)?;
        if target.kind == ChannelKind::Dm {
            return Err(Reject::new(
                "no_files_in_dm",
                "Files cannot be sent in direct messages.",
            ));
        }
        if !app.can(me, Perm::Attach, &target) {
            return Err(Reject::forbidden());
        }
        active(me)?;
        if size == 0 || size > cfg.max_upload_mb.saturating_mul(MB) {
            return Err(Reject::new(
                "too_large",
                "That file is larger than this server takes.",
            ));
        }
        app.tickets.expire(&app.files);
        let used = u64::try_from(app.db.storage_used()?).unwrap_or(0);
        let quota = cfg.storage_quota_gb.saturating_mul(1_000 * MB);
        // Each member has a share of that room, so that no one fills it
        // for everyone. What they stored is counted from the database, so
        // the share is kept however they connect.
        let mine = match cfg.member_storage() {
            Some(share) => (
                u64::try_from(app.db.storage_of(&self.user)?).unwrap_or(0),
                share,
            ),
            None => (0, u64::MAX),
        };
        // The ticket first: a refused fifth one must not use up the day.
        let ticket =
            match app
                .tickets
                .open_within(&self.user, id, size, sha256, (used, quota), mine)
            {
                Ok(ticket) => ticket,
                Err(Refused::Full) => {
                    return Err(Reject::new(
                        "quota",
                        "This server has no room for more files.",
                    ));
                }
                Err(Refused::Share) => {
                    return Err(Reject::new(
                        "quota",
                        "You have stored as much as one member may on this server.",
                    ));
                }
                Err(Refused::Busy) => {
                    return Err(Reject::new(
                        "rate_limited",
                        "Finish the uploads you started first.",
                    ));
                }
            };
        let day = db::now_ms() / 86_400_000;
        let daily = i64::try_from(cfg.upload_daily_mb.saturating_mul(MB)).unwrap_or(i64::MAX);
        let counted = i64::try_from(size)
            .unwrap_or(i64::MAX)
            .max(db::FILE_COUNTS_MIN);
        if !app.db.count_upload(&self.user, day, counted, daily)? {
            app.tickets.close(&ticket);
            return Err(Reject::new(
                "daily_limit",
                "You have uploaded as much as you may today. Try again tomorrow.",
            ));
        }
        let base = cfg
            .public_url
            .as_deref()
            .unwrap_or("")
            .trim_end_matches('/');
        let url = format!("{base}/api/upload/{ticket}");
        app.send_to(
            self.session,
            &ServerMsg::FileTicket {
                id: id.to_owned(),
                url,
            },
        );
        Ok(())
    }

    /// Passes a poke on to every device of its receiver. Nothing is kept,
    /// logged or told to anyone else.
    fn poke(&self, me: &Member, to: &str, id: &str, ts: i64, text: &str, sig: &str) -> Reply {
        let app = &self.app;
        active(me)?;
        if !valid_id(id) {
            return Err(Reject::bad("Invalid poke id."));
        }
        check_ts(ts)?;
        check_poke_text(text)?;
        if to == me.id || !auth::is_hex(to, 64) || app.db.user(to)?.is_none() {
            return Err(Reject::not_found("Member"));
        }
        if !auth::verify(
            &self.user,
            &auth::poke_payload(app.key.id(), to, id, ts, text),
            sig,
        ) {
            return Err(Reject::new("bad_signature", "Signature check failed."));
        }
        // What is malformed costs a request like any other; an attempt that
        // could ring costs a poke, delivered or not.
        if !self.budgets.pokes.take() {
            return Err(Reject::new("rate_limited", "You are poking too often."));
        }
        // Whom a guest has no conversation with is not for them to poke, and
        // they are told so before anything about that person.
        let talking = app
            .dm(me, &auth::dm_channel_id(app.key.id(), &self.user, to))?
            .is_some();
        if !talking {
            self.no_guest(me)?;
        }
        // Whether someone is online is no secret: the member list says so.
        if !app.is_online(to) {
            return Err(Reject::new("offline", "This person is not online."));
        }
        // Not told why, as with a message: a block is the blocker's own business.
        if app.db.blocked_by(to)?.contains(&self.user) {
            return Err(Reject::new("blocked", "This poke cannot be delivered."));
        }
        // A poke carries words like a message: whoever takes no new
        // conversations takes pokes only from those they already talk to.
        if !talking && !app.db.dm_open(to)? {
            return Err(Reject::new(
                "blocked",
                "This person takes pokes only from people they talk to.",
            ));
        }
        app.send_to_user(
            to,
            &ServerMsg::Poke {
                from: self.user.clone(),
                id: id.to_owned(),
                ts,
                text: text.to_owned(),
                sig: sig.to_owned(),
            },
        );
        app.send_to(self.session, &ServerMsg::Poked { id: id.to_owned() });
        Ok(())
    }

    /// What a signed action says, if its form and its signature hold.
    fn signed_action(&self, id: &str, ts: i64, act: &str, sig: &str) -> Reply<Action> {
        if !valid_id(id) {
            return Err(Reject::bad("Invalid action id."));
        }
        if act.len() > MAX_ENC_ACT_LEN || !auth::one_line(act) {
            return Err(Reject::bad("Invalid action."));
        }
        check_ts(ts)?;
        let payload = auth::act_payload(self.app.key.id(), id, ts, act);
        if !auth::verify(&self.user, &payload, sig) {
            return Err(Reject::new("bad_signature", "Signature check failed."));
        }
        let action: Action = serde_json::from_str(act)
            .map_err(|_| Reject::new("unsupported", "This server does not know that action."))?;
        let long = matches!(&action, Action::AclSet { channel, .. } if is_enc_channel(channel));
        if act.len() > MAX_META_LEN && !long {
            return Err(Reject::bad("Invalid action."));
        }
        Ok(action)
    }

    /// A signed action: checked, applied and acknowledged with `acted`.
    /// `state`: what came beside a `channel_create`.
    fn act(
        &self,
        me: &Member,
        id: &str,
        ts: i64,
        act: &str,
        sig: &str,
        state: Option<schatter_mls::wire::State>,
    ) -> Reply {
        self.limit(&self.budgets.actions)?;
        let action = self.signed_action(id, ts, act, sig)?;
        // Said before in these very words (the answer got lost): confirmed
        // again, before anything looks at whether it could still be done.
        // It could not: the role is given, the member gone.
        let said = self.app.db.audit_entry(id)?;
        if said.is_some_and(|(actor, stored)| actor == self.user && stored == act) {
            let id = id.to_owned();
            self.app.send_to(self.session, &ServerMsg::Acted { id });
            return Ok(());
        }
        let audit = Audit {
            id,
            actor: &self.user,
            ts,
            act,
            sig: Some(sig),
            scope: None,
            // Counted against the day's text for a member, who has few
            // actions to take and no reason to take them all day. Not for
            // those who run the server: having talked a lot must never be
            // why a moderator cannot remove someone. And leaving is free
            // to everyone.
            free: me.role >= Role::Mod || matches!(action, Action::Leave),
        };
        self.apply(me, action, &audit, state)
    }

    /// Writes the audit log entry and `change` in one transaction, and
    /// acknowledges a signed action. `None`: this action was applied before
    /// (a retry); it is acknowledged again and nothing else happens.
    fn commit<T>(
        &self,
        audit: &Audit<'_>,
        change: impl FnOnce(&rusqlite::Transaction<'_>) -> Result<T>,
    ) -> Reply<Option<T>> {
        self.commit_dropping(audit, |tx| Ok((change(tx)?, Vec::new())))
    }

    /// Confirms an action that asks for what is so already. Nothing is
    /// written, logged or passed on: it changed nothing. It is confirmed
    /// all the same, since whoever asked is waiting for an answer and the
    /// server is as they wanted it.
    fn unchanged(&self, audit: &Audit<'_>) {
        if audit.sig.is_some() {
            let id = audit.id.to_owned();
            self.app.send_to(self.session, &ServerMsg::Acted { id });
        }
    }

    /// Like [`Self::commit`], for a change that may leave blobs unused: it
    /// returns their hashes too, which are unlinked after the commit and
    /// before the acknowledgement.
    fn commit_dropping<T>(
        &self,
        audit: &Audit<'_>,
        change: impl FnOnce(&rusqlite::Transaction<'_>) -> Result<(T, Vec<String>)>,
    ) -> Reply<Option<T>> {
        // What is logged is kept for good, and counted like what is written:
        // an action can carry anything next to what the server reads of it.
        // Counted in the same transaction, so that only what is stored uses
        // up the day: not a retry, and not an action that finds its target
        // gone.
        let charge = match audit.free {
            true => None,
            false => self.text_charge(audit.act, None, 1),
        };
        let counted = |tx: &rusqlite::Transaction<'_>| {
            if let Some((day, bytes, most)) = charge
                && !db::count_text(tx, &self.user, day, bytes, most)?
            {
                return Err(DailyLimit.into());
            }
            change(tx)
        };
        let done = match self.app.db.audited(audit, counted) {
            Err(e) if e.is::<DailyLimit>() => return Err(daily_limit()),
            Err(e) => match e.downcast_ref::<db::Gone>() {
                Some(db::Gone(what)) => return Err(Reject::not_found(what)),
                None => return Err(e.into()),
            },
            Ok(done) => done,
        };
        let done = done.map(|(out, gone)| {
            self.app.files.remove(&self.app.db, &gone);
            out
        });
        // A retry is the same statement by the same person. An id used
        // again for anything else was not applied and is not confirmed.
        if done.is_none() {
            let same = self
                .app
                .db
                .audit_entry(audit.id)?
                .is_some_and(|(actor, act)| actor == audit.actor && act == audit.act);
            if !same {
                return Err(Reject::bad("Duplicate action id."));
            }
        }
        if audit.sig.is_some() {
            let id = audit.id.to_owned();
            self.app.send_to(self.session, &ServerMsg::Acted { id });
        }
        Ok(done)
    }

    /// A change to the server made by a frame that carries no signature:
    /// the soundboard, the sound slots, the server's picture. It is written
    /// to the audit log in the same transaction, unsigned (`sig: null`), so
    /// that the log shows who did it on the server's word.
    fn server_change<T>(
        &self,
        act: serde_json::Value,
        change: impl FnOnce(&rusqlite::Transaction<'_>) -> Result<T>,
    ) -> Reply<T> {
        let act = act.to_string();
        let id = auth::random_hex::<16>();
        let audit = Audit {
            id: &id,
            actor: &self.user,
            ts: db::now_ms(),
            act: &act,
            sig: None,
            scope: None,
            free: true,
        };
        self.commit(&audit, change)?
            .ok_or_else(|| Reject::bad("Duplicate action id."))
    }

    /// The member `user` if `me` may moderate them: only someone strictly
    /// below oneself. Someone who is not a member ranks lowest.
    fn below(&self, me: &Member, user: &str) -> Reply<Option<Member>> {
        require(me, Role::Mod)?;
        let target = self.app.db.user(user)?;
        let role = target.as_ref().map_or(Role::Member, |t| t.role);
        if user == me.id || role >= me.role {
            return Err(Reject::forbidden());
        }
        Ok(target)
    }

    /// Whether `me` may lift or replace the ban on `user`, if there is one:
    /// only someone at or above the rank of who made it. Someone who is no
    /// longer a member ranks lowest.
    fn may_change_ban(&self, me: &Member, user: &str) -> Reply {
        let Some(ban) = self.app.db.active_ban(user)? else {
            return Ok(());
        };
        let by = self.app.db.user(&ban.by)?;
        if by.map_or(Role::Member, |by| by.role) > me.role {
            return Err(Reject::forbidden());
        }
        Ok(())
    }

    fn member_below(&self, me: &Member, user: &str) -> Reply<Member> {
        self.below(me, user)?
            .ok_or_else(|| Reject::not_found("Member"))
    }

    /// Whether an access list is one: not too long, and naming only who
    /// and what exists.
    fn check_subjects(&self, subjects: &[String]) -> Reply {
        let app = &self.app;
        if subjects.len() > MAX_ACL_SUBJECTS {
            return Err(Reject::bad("That list is too long."));
        }
        let groups = app.db.groups()?;
        for subject in subjects {
            let known = match subject.split_once(':') {
                Some(("u", id)) => app.db.user(id)?.is_some(),
                Some(("g", id)) => groups.iter().any(|g| g.id == id),
                Some(("r", role)) => Role::parse(role).is_some(),
                _ => false,
            };
            if !known {
                return Err(Reject::bad("That list names someone or something unknown."));
            }
        }
        Ok(())
    }

    /// Tells everyone that `member` is no longer one, and ends their
    /// connections with the reason.
    fn remove(&self, member: &Member, code: &'static str, message: String) {
        let app = &self.app;
        app.voice_kick(&member.id, code);
        app.broadcast(&ServerMsg::Member {
            member: Member {
                online: false,
                gone: true,
                role: Role::Member,
                muted_until: None,
                avatar: None,
                card: None,
                skin: None,
                dm_key: None,
                ..member.clone()
            },
        });
        let reason = Reject::new(code, message).into_msg();
        app.close_user(&member.id, Some(&reason));
        app.mls_look();
    }

    /// Authority, validation, the change itself, then telling everyone.
    fn apply(
        &self,
        me: &Member,
        action: Action,
        audit: &Audit<'_>,
        state: Option<schatter_mls::wire::State>,
    ) -> Reply {
        let app = &self.app;
        let now = db::now_ms();
        // A timeout takes away taking part, and all the more deciding for
        // others. Leaving is the one thing left.
        if !matches!(action, Action::Leave) {
            active(me)?;
        }
        match action {
            Action::Leave => {
                if me.role == Role::Owner {
                    return Err(Reject::bad(
                        "The owner cannot leave the server. Hand it over first.",
                    ));
                }
                if self
                    .commit(audit, |tx| db::set_user_gone(tx, &me.id, "left", audit.id))?
                    .is_some()
                {
                    // No longer a member: out of voice at once, as with a
                    // kick or a ban, not when the connection is torn down.
                    app.voice_kick(&me.id, "left");
                    app.broadcast(&ServerMsg::Member {
                        member: Member {
                            online: false,
                            gone: true,
                            role: Role::Member,
                            avatar: None,
                            card: None,
                            skin: None,
                            dm_key: None,
                            ..me.clone()
                        },
                    });
                    app.close_user(&me.id, None);
                    app.mls_look();
                }
            }

            Action::Role { user, role } => {
                // Moderators give and take "Mitglied"; every other role is an admin's.
                require(
                    me,
                    if role <= Role::Regular {
                        Role::Mod
                    } else {
                        Role::Admin
                    },
                )?;
                let target = app
                    .db
                    .user(&user)?
                    .ok_or_else(|| Reject::not_found("Member"))?;
                if user == me.id || target.role >= me.role {
                    return Err(Reject::forbidden());
                }
                if role == Role::Owner {
                    // Handing the server over: only the owner, and only as
                    // a statement they signed.
                    if me.role != Role::Owner || audit.sig.is_none() {
                        return Err(Reject::forbidden());
                    }
                    if self.commit(audit, |tx| db::set_owner(tx, &user))?.is_some() {
                        // No mute of a moderator's holds for an owner.
                        app.voice_gag(&user, false);
                        self.broadcast_member(&me.id)?;
                        self.broadcast_member(&user)?;
                        resync(app, Some(&me.id))?;
                        resync(app, Some(&user))?;
                    }
                } else {
                    if role >= me.role {
                        return Err(Reject::forbidden());
                    }
                    if role == target.role {
                        return Err(Reject::bad("They have that role already."));
                    }
                    if self
                        .commit(audit, |tx| db::set_user_role(tx, &user, role))?
                        .is_some()
                    {
                        self.broadcast_member(&user)?;
                        // What they may see and do follows their role.
                        resync(app, Some(&user))?;
                    }
                }
            }

            Action::Bot { user, on } => {
                require(me, Role::Admin)?;
                let target = self.member_below(me, &user)?;
                if target.bot == on {
                    return Err(Reject::bad("Nothing to change."));
                }
                if self
                    .commit(audit, |tx| db::set_bot(tx, &user, on))?
                    .is_some()
                {
                    self.broadcast_member(&user)?;
                }
            }

            Action::Timeout {
                user,
                until,
                reason,
            } => {
                let target = self.member_below(me, &user)?;
                check_reason(reason.as_deref())?;
                if until.is_none() && target.muted_until.is_none() {
                    return Err(Reject::bad("They are not timed out."));
                }
                // The end is a time on the moderator's clock. The longest
                // timeout from a clock that runs a little ahead is still
                // the longest, so the check gives an hour.
                let most = MAX_TIMEOUT_MS + TIMEOUT_SLACK_MS;
                if until.is_some_and(|until| until <= now || until - now > most) {
                    return Err(Reject::bad("A timeout lasts at most 28 days."));
                }
                if until == target.muted_until {
                    self.unchanged(audit);
                    return Ok(());
                }
                if self
                    .commit(audit, |tx| db::set_muted_until(tx, &user, until))?
                    .is_some()
                {
                    if until.is_some() {
                        app.voice_kick(&user, "timed_out");
                        // Nor do they sit at a table (fix-05, R19-2).
                        app.tables_take_off(|_, _, seat| seat.user == user);
                    }
                    self.broadcast_member(&user)?;
                }
            }

            Action::Kick { user, reason } => {
                let target = self.member_below(me, &user)?;
                check_reason(reason.as_deref())?;
                if self
                    .commit(audit, |tx| db::set_user_gone(tx, &user, "kicked", audit.id))?
                    .is_some()
                {
                    let reason = reason.map(|r| format!(" Reason: {r}")).unwrap_or_default();
                    let message = format!("You were removed from this server.{reason}");
                    self.remove(&target, "kicked", message);
                }
            }

            Action::Ban {
                user,
                until,
                reason,
                purge,
                block_addr,
            } => {
                if !auth::is_hex(&user, 64) {
                    return Err(Reject::bad("Invalid user id."));
                }
                let target = self.below(me, &user)?;
                self.may_change_ban(me, &user)?;
                check_reason(reason.as_deref())?;
                if until.is_some_and(|until| until <= now) {
                    return Err(Reject::bad("The ban would already be over."));
                }
                if until.is_some_and(|until| !valid_time(until)) {
                    return Err(Reject::bad("A ban that long is one without an end."));
                }
                let purge = purge.filter(|seconds| *seconds > 0);
                // Any key can be banned, so the list needs an end. Changing
                // a ban that exists adds nothing to it.
                let most = app.cfg.max_bans;
                if most > 0
                    && app.db.bans_in_force()? >= most
                    && app.db.active_ban(&user)?.is_none()
                {
                    return Err(Reject::bad(format!(
                        "This server holds {most} bans, which is the most it keeps. Lift some first."
                    )));
                }
                // What they wrote at or after this time goes, in batches
                // (fix-05, R03-4): the first one with the ban, the rest in
                // turns of their own after it.
                let cutoff = purge.map(|seconds| now.saturating_sub(seconds.saturating_mul(1000)));
                let done = self.commit_dropping(audit, |tx| {
                    db::drop_expired_bans(tx)?;
                    db::insert_ban(tx, &user, &me.id, until, reason.as_deref(), audit.id)?;
                    match cutoff {
                        Some(cutoff) => {
                            let purge = db::purge_messages(tx, &user, &me.id, cutoff, i64::MAX)?;
                            let gone = purge.gone.clone();
                            Ok((Some(purge), gone))
                        }
                        None => Ok((None, Vec::new())),
                    }
                })?;
                if let Some(purged) = done {
                    if block_addr {
                        app.block_addresses_of(&user);
                    }
                    if let (Some(purge), Some(cutoff)) = (purged, cutoff) {
                        // A batch that blanked nothing tells nobody (fix-02).
                        if purge.purged > 0 {
                            app.broadcast(&ServerMsg::Purged {
                                user: user.clone(),
                                since_seq: purge.since_seq,
                            });
                        }
                        if purge.more {
                            purge_on(
                                app.clone(),
                                user.clone(),
                                me.id.clone(),
                                cutoff,
                                purge.since_seq,
                            );
                        }
                    }
                    if let Some(target) = target {
                        let reason = reason.map(|r| format!(" Reason: {r}")).unwrap_or_default();
                        let message = format!("You are banned from this server.{reason}");
                        self.remove(&target, "banned", message);
                    }
                }
            }

            Action::Unban { user } => {
                require(me, Role::Mod)?;
                if !auth::is_hex(&user, 64) || app.db.active_ban(&user)?.is_none() {
                    return Err(Reject::not_found("Ban"));
                }
                self.may_change_ban(me, &user)?;
                if self
                    .commit(audit, |tx| db::delete_ban(tx, &user))?
                    .is_some()
                {
                    app.unblock_addresses_of(&user);
                }
            }

            Action::VoiceMute { user, on } => {
                self.member_below(me, &user)?;
                // A mute is given only to someone in a voice channel this
                // moderator can see, as with `voice_kick`: in none, or in
                // one hidden from them, is the same answer. Lifting one
                // reaches wherever they are, so that no mute is left that
                // nobody can lift. Whether someone is muted is no secret
                // to a moderator: the audit log shows it.
                if on {
                    let seen = app
                        .voice_channel_of(&user)
                        .is_some_and(|channel| app.allowed(me, Perm::View, &channel));
                    if !seen {
                        return Err(Reject::not_found("Voice connection"));
                    }
                }
                // Kept in the database: a restart lifts nothing.
                if app.db.voice_muted(&user)? == on {
                    return Err(Reject::bad("Nothing to change."));
                }
                if self
                    .commit(audit, |tx| db::set_voice_muted(tx, &user, on))?
                    .is_some()
                {
                    app.voice_gag(&user, on);
                }
            }

            Action::VoiceKick { user } => {
                self.member_below(me, &user)?;
                // In no voice channel, or in one this moderator cannot see:
                // the same answer, or it would tell which.
                let seen = app
                    .voice_channel_of(&user)
                    .is_some_and(|channel| app.allowed(me, Perm::View, &channel));
                if !seen {
                    return Err(Reject::not_found("Voice connection"));
                }
                if self.commit(audit, |_| Ok(()))?.is_some() {
                    app.voice_kick(&user, "kicked");
                }
            }

            Action::InviteCreate {
                max_uses,
                expires_in,
            } => {
                if !app.server_info().member_invites {
                    require(me, Role::Mod)?;
                }
                self.no_guest(me)?;
                active(me)?;
                let code = auth::random_code();
                let expires_at = expires_in
                    .filter(|s| *s > 0)
                    .map(|s| now.saturating_add(s.saturating_mul(1000)));
                if expires_at.is_some_and(|at| !valid_time(at)) {
                    return Err(Reject::bad(
                        "An invite that lasts that long is one that does not expire.",
                    ));
                }
                let max_uses = max_uses.filter(|n| *n > 0);
                // Invites are kept, listed and logged, so nobody makes them
                // without end.
                let most = if me.role >= Role::Mod {
                    MAX_INVITES_PER_MOD
                } else {
                    MAX_INVITES_PER_MEMBER
                };
                if app.db.live_invites_by(&me.id)? >= most {
                    let help = match me.role >= Role::Mod {
                        true => "Revoke some first.",
                        false => "Revoke some, or ask a moderator to.",
                    };
                    return Err(Reject::bad(format!(
                        "You have {most} invites that still work. {help}"
                    )));
                }
                // A retried action gets no second code: the client asks again
                // with a new id.
                if self
                    .commit(audit, |tx| {
                        db::drop_dead_invites(tx, &me.id)?;
                        db::insert_invite(tx, &code, &me.id, max_uses, expires_at)
                    })?
                    .is_some()
                {
                    app.send_to(self.session, &ServerMsg::Invite { code });
                }
            }

            Action::InviteRevoke { code } => {
                let maker = match auth::is_code(&code) {
                    true => app.db.invite_maker(&code)?,
                    false => None,
                };
                // Moderators end any of them, everyone else those they made:
                // someone else's is refused like one that is not there.
                if maker.is_none_or(|maker| me.role < Role::Mod && maker != me.id) {
                    return Err(Reject::not_found("Invite"));
                }
                self.commit(audit, |tx| db::revoke_invite(tx, &code))?;
            }

            Action::ChannelCreate {
                name,
                kind,
                view,
                enc,
                id,
                state: hash,
            } => {
                require(me, Role::Admin)?;
                // Not made in the clear where somebody asked for more.
                if enc.is_some() || id.is_some() || hash.is_some() || state.is_some() {
                    let asked = mls::Wanted {
                        name,
                        kind,
                        view,
                        enc,
                        id,
                        hash,
                    };
                    return self.mls_create(me, asked, state, audit);
                }
                // An empty list would be no list, and the channel open.
                let view = view.filter(|subjects| !subjects.is_empty());
                if let Some(subjects) = &view {
                    self.check_subjects(subjects)?;
                }
                if kind == ChannelKind::Dm {
                    return Err(Reject::bad("Conversations are not created this way."));
                }
                let name = clean_name(&name, MAX_CHANNEL_NAME_LEN)
                    .ok_or_else(|| bad_name(&name, "Channel names", MAX_CHANNEL_NAME_LEN))?;
                if app.db.channel_count()? >= MAX_CHANNELS {
                    return Err(Reject::bad(format!(
                        "A server has at most {MAX_CHANNELS} channels."
                    )));
                }
                let id = auth::random_hex::<12>();
                let audit = &audit.about(&id);
                let made = self.commit(audit, |tx| {
                    let channel = db::insert_channel(tx, &id, &name, kind)?;
                    // In the same breath: there is no moment in which the
                    // channel exists and is not yet closed to the others.
                    if let Some(subjects) = &view {
                        db::set_acl(tx, &id, Perm::View.as_str(), Some(subjects))?;
                    }
                    Ok(channel)
                })?;
                if let Some(channel) = made {
                    // For clients from before access lists; the others take
                    // it, with what they may do in it, from the resync. Only
                    // to who may see it: the server's default list can keep
                    // a new channel from most.
                    let id = channel.id.clone();
                    app.broadcast_channel(&id, &ServerMsg::Channel { channel });
                    resync(app, None)?;
                }
            }

            Action::ChannelUpdate {
                id,
                name,
                topic,
                position,
            } => {
                require(me, Role::Admin)?;
                let current = self.managed(&id)?;
                let name = match name {
                    Some(name) => {
                        Some(clean_name(&name, MAX_CHANNEL_NAME_LEN).ok_or_else(|| {
                            bad_name(&name, "Channel names", MAX_CHANNEL_NAME_LEN)
                        })?)
                    }
                    None => None,
                };
                let topic = topic.map(|t| t.trim().to_owned());
                if topic.as_deref().is_some_and(|t| {
                    t.chars().count() > MAX_TOPIC_LEN
                        || t.chars().any(|c| c.is_control() || is_deceptive(c))
                }) {
                    return Err(Reject::bad(
                        "Topics are one line of at most 200 characters.",
                    ));
                }
                // Up to one behind the last, which can stand further back than
                // that on a server from before places were counted anew.
                let most = app.db.last_position()?.saturating_add(1).max(100_000);
                if position.is_some_and(|p| !(0..=most).contains(&p)) {
                    return Err(Reject::bad("Invalid position."));
                }
                // Moving a channel to where it is, ahead of none that
                // shares that place, moves nothing.
                let position = match position {
                    Some(p) if p == current.position && !app.db.position_shared(&id, p)? => None,
                    other => other,
                };
                if name.as_deref().is_none_or(|n| n == current.name)
                    && topic.as_deref().is_none_or(|t| t == current.topic)
                    && position.is_none()
                {
                    return Err(Reject::bad("Nothing to change."));
                }
                let audit = &audit.about(&id);
                if self
                    .commit(audit, |tx| {
                        db::update_channel(tx, &id, name.as_deref(), topic.as_deref(), position)
                    })?
                    .is_some()
                {
                    resync(app, None)?;
                }
            }

            // Who is in an encrypted channel.
            Action::AclSet {
                channel,
                perm,
                subjects,
            } if is_enc_channel(&channel) && perm == Perm::View.as_str() => {
                self.mls_acl(me, &channel, subjects, audit)?;
            }

            Action::AclSet {
                channel,
                perm,
                subjects,
            } => {
                require(me, Role::Admin)?;
                if !channel.is_empty() {
                    self.managed(&channel)?;
                }
                let perm = Perm::parse(&perm).ok_or_else(|| Reject::bad("Unknown permission."))?;
                if let Some(subjects) = &subjects {
                    self.check_subjects(subjects)?;
                }
                let scoped = audit.about(&channel);
                let audit = if channel.is_empty() { audit } else { &scoped };
                // The list as it stands, in the order the database gives
                // it, against what is asked for, each subject once.
                let now_list = app.db.acl(&channel)?.remove(perm.as_str());
                let mut asked = subjects.clone().unwrap_or_default();
                asked.sort();
                asked.dedup();
                if now_list.unwrap_or_default() == asked {
                    self.unchanged(audit);
                    return Ok(());
                }
                if self
                    .commit(audit, |tx| {
                        db::set_acl(tx, &channel, perm.as_str(), subjects.as_deref())
                    })?
                    .is_some()
                {
                    resync(app, None)?;
                }
            }

            Action::GroupCreate { name, color } => {
                require(me, Role::Admin)?;
                let name = clean_name(&name, MAX_NAME_LEN)
                    .ok_or_else(|| bad_name(&name, "Group names", MAX_NAME_LEN))?;
                check_color(color.as_deref())?;
                if app.db.groups()?.len() >= MAX_GROUPS {
                    return Err(Reject::bad(format!(
                        "A server has at most {MAX_GROUPS} groups."
                    )));
                }
                let id = auth::random_hex::<8>();
                if self
                    .commit(audit, |tx| {
                        db::insert_group(tx, &id, &name, color.as_deref())
                    })?
                    .is_some()
                {
                    resync(app, None)?;
                }
            }

            Action::GroupUpdate { id, name, color } => {
                require(me, Role::Admin)?;
                let name = match name {
                    Some(name) => Some(
                        clean_name(&name, MAX_NAME_LEN)
                            .ok_or_else(|| bad_name(&name, "Group names", MAX_NAME_LEN))?,
                    ),
                    None => None,
                };
                check_color(color.as_deref())?;
                let groups = app.db.groups()?;
                let Some(group) = groups.iter().find(|g| g.id == id) else {
                    return Err(Reject::not_found("Group"));
                };
                if name.as_ref().is_none_or(|name| *name == group.name)
                    && color
                        .as_ref()
                        .is_none_or(|c| Some(c) == group.color.as_ref())
                {
                    self.unchanged(audit);
                    return Ok(());
                }
                if self
                    .commit(audit, |tx| {
                        db::update_group(tx, &id, name.as_deref(), color.as_deref())
                    })?
                    .is_some()
                {
                    resync(app, None)?;
                }
            }

            Action::GroupDelete { id } => {
                require(me, Role::Admin)?;
                if !app.db.groups()?.iter().any(|g| g.id == id) {
                    return Err(Reject::not_found("Group"));
                }
                if app.db.group_in_use(&id)? {
                    return Err(Reject::bad(
                        "This group is on the access list of a channel. Take it off there first.",
                    ));
                }
                if self
                    .commit(audit, |tx| db::delete_group(tx, &id))?
                    .is_some()
                {
                    resync(app, None)?;
                }
            }

            Action::GroupMember { group, user, on } => {
                require(me, Role::Admin)?;
                if !app.db.groups()?.iter().any(|g| g.id == group) {
                    return Err(Reject::not_found("Group"));
                }
                let Some(target) = app.db.user(&user)? else {
                    return Err(Reject::not_found("Member"));
                };
                if target.groups.contains(&group) == on {
                    return Err(Reject::bad("Nothing to change."));
                }
                if on && target.groups.len() >= MAX_GROUPS_PER_MEMBER {
                    return Err(Reject::bad(format!(
                        "A member is in at most {MAX_GROUPS_PER_MEMBER} groups."
                    )));
                }
                if self
                    .commit(audit, |tx| db::set_group_member(tx, &group, &user, on))?
                    .is_some()
                {
                    resync(app, None)?;
                }
            }

            Action::ChannelDelete { id } => {
                require(me, Role::Admin)?;
                self.managed(&id)?;
                // A voice channel is emptied first, while those who see it
                // can still be told who left. So what the commit could
                // still refuse this for, an id that stands for another
                // action, is asked before: a refusal must not have thrown
                // everyone out on its way.
                if app.db.audit_entry(audit.id)?.is_some() {
                    return Err(Reject::bad("Duplicate action id."));
                }
                app.voice_close_channel(&id);
                // Who could see it is told that it is gone; to the others it
                // was never there.
                let audience = app.seers(&id);
                let readers = app.audience(&id);
                let audit = &audit.about(&id);
                if self
                    .commit_dropping(audit, |tx| {
                        if is_enc_channel(&id) {
                            db::mls::drop_channel(tx, &id, audit.id)?;
                        }
                        db::delete_channel(tx, &id)
                    })?
                    .is_some()
                {
                    // Nobody sits at a table of a channel that is gone.
                    app.tables_take_off(|_, channel, _| channel == id);
                    if is_enc_channel(&id) {
                        app.rooms.forget(&id);
                        self.mls_gone(&id, &readers, audit.id)?;
                    }
                    app.broadcast_to(&id.clone(), &audience, &ServerMsg::ChannelDeleted { id });
                }
            }

            Action::FileMove {
                file,
                from,
                folder,
                name,
            } => {
                let entry = self.managed_file(me, &file, &from)?;
                if !valid_folder(&folder) || !valid_file_name(&name) {
                    return Err(Reject::bad("That is not a valid folder or file name."));
                }
                // ponytail: a move that changes nothing is refused rather than
                // logged; the browser never offers one.
                if (folder.as_str(), name.as_str()) == (entry.folder.as_str(), entry.name.as_str())
                {
                    return Err(Reject::bad("The file is already there."));
                }
                let audit = &audit.about(&entry.channel);
                if self
                    .commit(audit, |tx| db::move_file(tx, &file, &folder, &name))?
                    .is_some()
                {
                    self.file_changed(&entry)?;
                }
            }

            Action::FileDelete { file, name } => {
                let entry = self.managed_file(me, &file, &name)?;
                let audit = &audit.about(&entry.channel);
                if self
                    .commit_dropping(audit, |tx| Ok(((), db::delete_file(tx, &file)?)))?
                    .is_some()
                {
                    self.file_changed(&entry)?;
                }
            }

            Action::ServerUpdate { name, invites_by } => {
                require(me, Role::Owner)?;
                let name = match name {
                    Some(name) => Some(
                        clean_name(&name, MAX_SERVER_NAME_LEN)
                            .ok_or_else(|| bad_name(&name, "Server names", MAX_SERVER_NAME_LEN))?,
                    ),
                    None => None,
                };
                let member_invites = match invites_by.as_deref() {
                    Some("member") => Some(true),
                    Some("mod") => Some(false),
                    Some(_) => return Err(Reject::bad("Invites are made by mod or member.")),
                    None => None,
                };
                let now_is = app.server_info();
                if name.as_deref().is_none_or(|n| n == now_is.name)
                    && member_invites.is_none_or(|m| m == now_is.member_invites)
                {
                    return Err(Reject::bad("Nothing to change."));
                }
                let done = self.commit(audit, |tx| {
                    if let Some(name) = &name {
                        db::set_meta(tx, "server_name", name)?;
                    }
                    if let Some(by) = &invites_by {
                        db::set_meta(tx, "invites_by", by)?;
                    }
                    Ok(())
                })?;
                if done.is_some() {
                    app.updated(name.as_deref(), member_invites);
                }
            }

            // Its own action rather than a field of `server_update`, which
            // is the owner's alone: admins may switch tables too. And a
            // server from before tables refuses an action it does not know
            // as such, where it would take an unknown field of
            // `server_update` for "nothing to change".
            Action::Tables { on } => {
                require(me, Role::Admin)?;
                if app.cfg.no_tables {
                    return Err(Reject::new(
                        "tables_off",
                        "The operator keeps tables off on this server.",
                    ));
                }
                if on == app.tables_on() {
                    return Err(Reject::bad(if on {
                        "Tables are on already."
                    } else {
                        "Tables are off already."
                    }));
                }
                let value = if on { "on" } else { "off" };
                let done = self.commit(audit, |tx| {
                    db::set_meta(tx, crate::app::TABLES_SETTING, value)
                })?;
                if done.is_some() {
                    app.tables_switched(on);
                }
            }

            // The owner's: whether whoever joins is a guest at first.
            Action::Guests { on, promote, lobby } => {
                require(me, Role::Owner)?;
                if on == app.guests_on() {
                    return Err(Reject::bad("Nothing to change."));
                }
                if !on && (promote || lobby.is_some()) {
                    return Err(Reject::bad(
                        "Only switching guest mode on makes members or a lobby.",
                    ));
                }
                let lobby = match lobby {
                    Some(name) => {
                        if app.db.channel_count()? >= MAX_CHANNELS {
                            return Err(Reject::bad(format!(
                                "A server has at most {MAX_CHANNELS} channels."
                            )));
                        }
                        let name = clean_name(&name, MAX_CHANNEL_NAME_LEN).ok_or_else(|| {
                            bad_name(&name, "Channel names", MAX_CHANNEL_NAME_LEN)
                        })?;
                        Some((auth::random_hex::<12>(), name))
                    }
                    None => None,
                };
                // All of it or nothing: there is no moment in which those
                // who were here are guests, or guests have no lobby.
                let value = if on { "on" } else { "off" };
                let done = self.commit(audit, |tx| {
                    db::set_meta(tx, crate::app::GUESTS_SETTING, value)?;
                    if promote {
                        db::promote_members(tx)?;
                    }
                    if let Some((id, name)) = &lobby {
                        db::insert_lobby(tx, id, name)?;
                    }
                    Ok(())
                })?;
                if done.is_some() {
                    app.guests_switched(on);
                    // Everyone sees something else now.
                    resync(app, None)?;
                }
            }

            // The owner's: who earns cases, and whether there are any.
            Action::Cases { on, group } => {
                require(me, Role::Owner)?;
                // `""` names no group. A group that is named has to be one.
                let group = group.map(|g| Some(g).filter(|g| !g.is_empty()));
                if let Some(Some(id)) = &group
                    && !app.db.groups()?.iter().any(|g| &g.id == id)
                {
                    return Err(Reject::not_found("Group"));
                }
                let on = on.filter(|on| *on != app.cases_on());
                let now_group = app.cases_group()?;
                let group = group.filter(|g| *g != now_group);
                if on.is_none() && group.is_none() {
                    return Err(Reject::bad("Nothing to change."));
                }
                let done = self.commit(audit, |tx| {
                    if let Some(on) = on {
                        db::set_meta(tx, crate::cases::SETTING, if on { "on" } else { "off" })?;
                    }
                    if let Some(group) = &group {
                        db::set_cases_group(tx, group.as_deref())?;
                    }
                    Ok(())
                })?;
                if done.is_some() {
                    if let Some(on) = on {
                        app.cases_switched(on);
                    }
                    // Who earns is said in `ready`, to everyone.
                    if group.is_some() {
                        resync(app, None)?;
                    }
                }
            }

            Action::CaseGift { user, n } => {
                require(me, Role::Owner)?;
                self.cases_on()?;
                let most = crate::cases::MAX_GIFT;
                if n == 0 || n > most {
                    return Err(Reject::bad(format!("A gift is 1 to {most} cases.")));
                }
                if app.db.user(&user)?.is_none() {
                    return Err(Reject::not_found("Member"));
                }
                // Not dropped silently: what does not fit is not given.
                let held = app.db.case_count(&user)?;
                if held.saturating_add(n) > crate::cases::MAX_CASES {
                    return Err(Reject::new(
                        "full",
                        "That is more cases than one member holds.",
                    ));
                }
                if self
                    .commit(audit, |tx| db::give_cases(tx, &user, n))?
                    .is_some()
                {
                    app.tell_cases(&user, today(), CaseChange::Gained(n, "gift"));
                }
            }
        }
        Ok(())
    }

    /// Editing: only the author, and only text and what hangs on it. What
    /// the message replies to stays what it was.
    #[allow(clippy::too_many_arguments)]
    fn edit_message(
        &self,
        me: &Member,
        channel: &str,
        id: &str,
        ts: i64,
        content: &str,
        meta: Option<&str>,
        sig: &str,
    ) -> Reply {
        let app = &self.app;
        self.limit(&self.budgets.messages)?;
        active(me)?;
        check_ts(ts)?;
        let of = self.channel(me, channel, ChannelKind::Text, Perm::Send)?;
        self.dm_reachable(channel)?;
        let message = self.message(me, &of, id)?;
        if message.author != me.id {
            return Err(Reject::forbidden());
        }
        if message.edit_ts.is_some_and(|previous| ts <= previous) {
            return Err(Reject::bad("A newer edit of this message exists."));
        }
        let (info, sealed) = read_meta(&of, meta)?;
        check_text(content, &info, &of)?;
        // An edit may drop files, never add or change one: each of its
        // entries is one of the stored meta's, as signed, in the same order.
        // Only the latest meta is stored, and edits only shrink the list, so
        // this is the same rule as against the first version.
        let files_of = |meta: Option<&str>| -> Vec<serde_json::Value> {
            meta.and_then(|m| serde_json::from_str::<serde_json::Value>(m).ok())
                .and_then(|v| v.get("files").and_then(|f| f.as_array().cloned()))
                .unwrap_or_default()
        };
        let (before, was) = read_meta(&of, message.meta.as_deref()).unwrap_or_default();
        // Whoever is no bot any more can still correct what they wrote as
        // one, with the commands it has, and offer no others.
        if info.cmds != before.cmds {
            may_offer(me, &info)?;
        }
        let (listed, stored) = (files_of(meta), files_of(message.meta.as_deref()));
        let mut rest = stored.iter();
        let subset = listed.iter().all(|f| rest.any(|s| s == f));
        if !subset || info.dir != before.dir {
            return Err(Reject::bad(
                "An edit can remove files from a message, not add or change them.",
            ));
        }
        // What the readers are told of when a file goes is what holds.
        if !listed.is_empty() && info.ttl != before.ttl {
            return Err(Reject::bad(
                "An edit cannot change how long the files of a message are kept.",
            ));
        }
        if info.re != message.reply_to {
            return Err(Reject::bad(
                "An edit cannot change what a message replies to.",
            ));
        }
        let payload =
            auth::edit_payload(app.key.id(), channel, id, ts, meta.unwrap_or(""), content);
        if !auth::verify(&self.user, &payload, sig) {
            return Err(Reject::new("bad_signature", "Signature check failed."));
        }
        if let Some(sealed) = &sealed {
            self.mls_edit(channel, sealed, was.as_ref())?;
        }
        // Checked like a new message, but an edit pings nobody. After the
        // signature (fix-05, R07-5): an unsigned probe learns nothing of
        // who may see the channel.
        // Only what the edit adds: whoever the message named already could be
        // named then, and may have left since.
        let added = MetaInfo {
            at: info
                .at
                .iter()
                .filter(|user| !before.at.contains(user))
                .cloned()
                .collect(),
            all: info.all && !before.all,
            here: info.here && !before.here,
            ..MetaInfo::default()
        };
        self.check_mentions(me, channel, &added, None)?;
        self.count_text(content, meta, 0)?;
        let keep: Vec<&str> = info.files.iter().map(|f| f.h.as_str()).collect();
        let gone = app.db.edit_message(id, content, meta, ts, sig, &keep)?;
        app.files.remove(&app.db, &gone);
        app.broadcast_about(
            channel,
            message.seq,
            &ServerMsg::Edited {
                channel: channel.to_owned(),
                id: id.to_owned(),
                content: content.to_owned(),
                meta: meta.map(str::to_owned),
                edit: Edit {
                    ts,
                    sig: sig.to_owned(),
                },
            },
        );
        if listed.len() < stored.len() {
            let files = app.db.live_files(&[id])?.remove(id).unwrap_or_default();
            app.broadcast_about(
                channel,
                message.seq,
                &ServerMsg::FileChanged {
                    channel: channel.to_owned(),
                    msg: id.to_owned(),
                    files,
                },
            );
        }
        Ok(())
    }

    /// Who a message may ping: members, and everyone only by a moderator.
    /// `answered`: who wrote what this replies to. Clients name them
    /// unasked, so where they no longer see the channel (they left, or are
    /// a guest now) they are not pinged, and the reply is still taken.
    fn check_mentions(
        &self,
        me: &Member,
        channel: &str,
        info: &MetaInfo,
        answered: Option<&str>,
    ) -> Reply<Vec<String>> {
        let app = &self.app;
        let mut pinged = Vec::with_capacity(info.at.len());
        if (info.all || info.here) && !app.allowed(me, Perm::MentionEveryone, channel) {
            return Err(Reject::forbidden());
        }
        for user in &info.at {
            // Someone who cannot see the channel is not told about it.
            match app.db.user(user)? {
                Some(member) if app.allowed(&member, Perm::View, channel) => {
                    pinged.push(user.clone());
                }
                _ if answered == Some(user.as_str()) => {}
                _ => return Err(Reject::bad("You can only mention members of this channel.")),
            }
        }
        Ok(pinged)
    }

    #[allow(clippy::too_many_arguments)]
    fn react(
        &self,
        me: &Member,
        channel: &str,
        id: &str,
        emoji: &str,
        on: bool,
        ts: i64,
        sig: &str,
    ) -> Reply {
        let app = &self.app;
        self.limit(&self.budgets.reactions)?;
        active(me)?;
        if !is_emoji(emoji) {
            return Err(Reject::bad("Reactions are emoji."));
        }
        check_ts(ts)?;
        let of = self.channel(me, channel, ChannelKind::Text, Perm::React)?;
        self.dm_reachable(channel)?;
        let message = self.message(me, &of, id)?;
        let payload = auth::react_payload(app.key.id(), channel, id, ts, on, emoji);
        if !auth::verify(&self.user, &payload, sig) {
            return Err(Reject::new("bad_signature", "Signature check failed."));
        }
        let changed = app
            .db
            .set_reaction(id, &me.id, emoji, on, ts, sig, MAX_REACTION_EMOJI)?
            .ok_or_else(|| Reject::bad("This message has all the reactions it can hold."))?;
        // A reaction is a signed row like a short message is: counted once
        // it is stored, and not when it was there already. One the day has
        // no room for is taken back, within the same turn.
        if on
            && changed
            && let Err(refused) = self.count_text("", None, 1)
        {
            app.db
                .set_reaction(id, &me.id, emoji, false, ts, sig, MAX_REACTION_EMOJI)?;
            return Err(refused);
        }
        if changed {
            app.broadcast_about(
                channel,
                message.seq,
                &ServerMsg::Reaction {
                    channel: channel.to_owned(),
                    id: id.to_owned(),
                    user: me.id.clone(),
                    emoji: emoji.to_owned(),
                    on,
                    ts,
                    sig: sig.to_owned(),
                },
            );
        }
        Ok(())
    }

    /// Deleting a message: its author, or a moderator who outranks them.
    fn delete_message(&self, me: &Member, channel: &str, id: &str, ts: i64, sig: &str) -> Reply {
        let app = &self.app;
        self.limit(&self.budgets.actions)?;
        check_ts(ts)?;
        let of = self.channel(me, channel, ChannelKind::Text, Perm::View)?;
        let floor = self.floor(me, &of)?;
        // One's own can always be taken back, also by a guest who wrote it
        // when they were here before.
        let (author, seq) = match app.db.message_ref(id)? {
            Some(message)
                if message.channel == channel
                    && (message.author == me.id || message.seq > floor) =>
            {
                (message.author, message.seq)
            }
            _ => return Err(Reject::not_found("Message")),
        };
        let payload = auth::delete_payload(app.key.id(), channel, id, ts);
        if !auth::verify(&self.user, &payload, sig) {
            return Err(Reject::new("bad_signature", "Signature check failed."));
        }
        if author == me.id {
            let gone = app.db.delete_message(id, &me.id, ts, sig)?;
            app.files.remove(&app.db, &gone);
        } else {
            // Whoever may manage messages here, over anyone they do not
            // rank below; a moderator only over those strictly below.
            active(me)?;
            let author_role = app.db.user(&author)?.map_or(Role::Member, |a| a.role);
            let outranked =
                author_role > me.role || (me.role >= Role::Mod && author_role == me.role);
            if !app.allowed(me, Perm::ManageMessages, channel) || outranked {
                return Err(Reject::forbidden());
            }
            // Moderation is logged. The entry carries the moderator's
            // signature over the deletion, which is what they signed.
            let act = serde_json::json!({
                "k": "message_delete", "channel": channel, "id": id,
                "author": author, "ts": ts, "sig": sig,
            })
            .to_string();
            let audit_id = auth::random_hex::<16>();
            let audit = Audit {
                id: &audit_id,
                actor: &me.id,
                ts,
                act: &act,
                sig: None,
                scope: Some(channel),
                free: true,
            };
            self.commit_dropping(&audit, |tx| {
                Ok(((), db::delete_message(tx, id, &me.id, ts, sig)?))
            })?;
        }
        let deleted = ServerMsg::Deleted {
            channel: channel.to_owned(),
            id: id.to_owned(),
            by: me.id.clone(),
            ts,
            sig: sig.to_owned(),
        };
        app.broadcast_about(channel, seq, &deleted);
        // Whoever asked is waiting for it, whatever they can see.
        if seq <= floor {
            app.send_to_user(&me.id, &deleted);
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn send_message(
        &self,
        me: &Member,
        channel: &str,
        id: &str,
        ts: i64,
        content: &str,
        meta: Option<&str>,
        sig: &str,
    ) -> Reply {
        let app = &self.app;
        if !self.budgets.messages.take() {
            return Err(Reject::new(
                "rate_limited",
                "You are sending messages too quickly.",
            ));
        }
        active(me)?;
        if !valid_id(id) {
            return Err(Reject::bad("Invalid message id."));
        }
        check_ts(ts)?;
        let target = self.channel(me, channel, ChannelKind::Text, Perm::Send)?;
        let peer = self.dm_reachable(channel)?;

        // The author signs what they said, so neither this server nor anyone
        // relaying the message later can alter or forge it.
        let (info, sealed) = read_meta(&target, meta)?;
        may_offer(me, &info)?;
        let payload = match meta {
            Some(meta) => auth::message_payload_v2(app.key.id(), channel, id, ts, meta, content),
            None => auth::message_payload(app.key.id(), channel, id, ts, content),
        };
        check_text(content, &info, &target)?;
        let mut answered = None;
        if let Some(original) = &info.re {
            // A reply points at a message that is there, in this channel.
            let original = self
                .message(me, &target, original)
                .map_err(|_| Reject::not_found("The message you reply to"))?;
            answered = Some(original.author);
        }
        // The signature before the mentions (fix-05, R07-5): whether
        // someone named may see the channel is told only to a message its
        // author signed.
        if !auth::verify(&self.user, &payload, sig) {
            return Err(Reject::new("bad_signature", "Signature check failed."));
        }
        if let Some(sealed) = &sealed {
            self.mls_message(channel, sealed)?;
        }
        let mut mentions = self.check_mentions(me, channel, &info, answered.as_deref())?;
        if info.here {
            // Everyone online now, which is who would see a ping "here".
            mentions.extend(
                app.sessions_of(channel, &app.audience(channel))
                    .into_values(),
            );
        }
        mentions.retain(|user| user != &me.id);
        mentions.sort();
        mentions.dedup();

        let ids: Vec<String> = info
            .files
            .iter()
            .map(|_| auth::random_hex::<16>())
            .collect();
        let now = db::now_ms();
        let mut rows = Vec::new();
        if !info.files.is_empty() {
            self.check_files(me, &target, &info)?;
        }
        // Last, so that only what would be stored uses up the day: not a
        // message sent again because its answer got lost.
        if app.db.message_ref(id)?.is_some() {
            return Err(Reject::bad("Duplicate message id."));
        }
        // Each person pinged is a row that is kept, "here" one for everyone
        // online: what is stored is what the author pays for.
        self.count_text(content, meta, mentions.len().saturating_add(1))?;
        if !info.files.is_empty() {
            for (f, fid) in info.files.iter().zip(&ids) {
                rows.push(db::FileRow {
                    id: fid,
                    channel,
                    folder: &info.dir,
                    name: &f.n,
                    hash: &f.h,
                    thumb: f.t.as_deref(),
                    size: i64::try_from(f.s).unwrap_or(i64::MAX),
                    uploader: &self.user,
                    ts: now,
                    msg: id,
                    ttl: info.ttl,
                });
            }
        }

        match app.db.insert_message(&NewMessage {
            id,
            channel,
            author: &self.user,
            content,
            meta,
            reply_to: info.re.as_deref(),
            mentions: &mentions,
            mention_all: info.all,
            ts,
            sig,
            files: &rows,
        })? {
            InsertMessage::Inserted(m) => {
                // The first message is how the other side learns that the
                // conversation exists, and so do the author's other devices:
                // `dm_open` was answered to the one connection that asked.
                if let Some(peer) = peer.filter(|_| target.last_seq == 0) {
                    if let Some(dm) = app.db.dm(channel, &peer)? {
                        app.send_to_user(&peer, &ServerMsg::Dm { dm });
                    }
                    if let Some(dm) = app.db.dm(channel, &me.id)? {
                        let mut mine = app.sessions_of(channel, &Some([me.id.clone()].into()));
                        mine.remove(&self.session);
                        app.send_to_sessions(mine.keys(), &ServerMsg::Dm { dm });
                    }
                }
                app.broadcast_channel(channel, &ServerMsg::Message { m: *m });
                Ok(())
            }
            InsertMessage::DuplicateId => Err(Reject::bad("Duplicate message id.")),
            InsertMessage::UploadUsed => Err(Reject::bad(
                "A file of this message was already attached to another message.",
            )),
        }
    }

    /// An ephemeral message: checked like a message, signed like one, and
    /// handed to the connections that may see the channel right now. It is
    /// not stored and not counted against the day's text, but what goes out
    /// is paid for from the `relay` budget, once for every connection.
    #[allow(clippy::too_many_arguments)]
    fn eph_send(
        &self,
        me: &Member,
        channel: &str,
        id: &str,
        ts: i64,
        ttl: u32,
        content: &str,
        meta: Option<&str>,
        sig: &str,
    ) -> Reply {
        let app = &self.app;
        if !valid_id(id) {
            return Err(Reject::bad("Invalid message id."));
        }
        check_ts(ts)?;
        if ts.abs_diff(db::now_ms()) > ephemeral::CLOCK_SLACK_MS.unsigned_abs() {
            return Err(Reject::bad(
                "Your clock is too far off to send an ephemeral message.",
            ));
        }
        if !(ephemeral::MIN_TTL..=ephemeral::MAX_TTL).contains(&ttl) {
            return Err(Reject::bad(
                "An ephemeral message is shown for 10 seconds to a day.",
            ));
        }
        let outer = match is_enc_channel(channel) {
            true => Some(read_sealed(meta)?),
            false => None,
        };
        let (files, sealed) = match meta {
            _ if outer.is_some() => (Vec::new(), true),
            Some(meta) => check_eph_meta(meta)?,
            None => (Vec::new(), false),
        };
        if sealed {
            check_sealed(content)?;
        } else {
            check_content(content, !files.is_empty())?;
        }
        // What is above costs nothing but reading the frame; what follows
        // asks the database, checks a signature and sends to everyone.
        if !self.budgets.messages.take() {
            return Err(Reject::new(
                "rate_limited",
                "You are sending messages too quickly.",
            ));
        }
        active(me)?;
        let target = self.channel(me, channel, ChannelKind::Text, Perm::Send)?;
        self.dm_reachable(channel)?;
        if sealed && outer.is_none() && target.kind != ChannelKind::Dm {
            return Err(not_sealed_here());
        }
        // Not even past the server, and not in a conversation either.
        if !files.is_empty() {
            self.no_guest(me)?;
        }
        // In a conversation files are not stored, so they are not refused
        // either: these are not stored anywhere.
        if !files.is_empty()
            && target.kind != ChannelKind::Dm
            && !app.can(me, Perm::Attach, &target)
        {
            return Err(Reject::forbidden());
        }
        let payload = auth::ephemeral_payload(
            app.key.id(),
            channel,
            id,
            ts,
            ttl,
            meta.unwrap_or(""),
            content,
        );
        if !auth::verify(&self.user, &payload, sig) {
            return Err(Reject::new("bad_signature", "Signature check failed."));
        }

        if let Some(outer) = &outer {
            if outer.re.is_some() {
                return Err(Reject::bad("An ephemeral message answers none."));
            }
            self.mls_message(channel, outer)?;
        }

        // Whoever may see the channel and is here now, except whoever has
        // blocked the author; this connection has it already.
        let mut to = app.sessions_of(channel, &app.audience(channel));
        to.remove(&self.session);
        // What the author is told, and what they pay, is counted before
        // the blocks are taken out (fix-05, R07-3): a block is the
        // blocker's business, and `to` would otherwise say how many of the
        // online viewers blocked them. So is whether files are awaited: a
        // transfer to nobody ends at its first piece, as one whose
        // recipients went away.
        let reach = to.len();
        let people = to
            .values()
            .filter(|u| **u != self.user)
            .collect::<std::collections::HashSet<_>>()
            .len();
        let mut blockers = std::collections::HashSet::new();
        for user in to.values().collect::<std::collections::BTreeSet<_>>() {
            if user != &self.user && app.db.blocks(user, &self.user)? {
                blockers.insert(user.clone());
            }
        }
        to.retain(|_, user| !blockers.contains(user));

        // Files are passed on for someone else: the sender's own other
        // connections need them no more than the sender does, and a slot
        // is not to be held by talking to oneself.
        let relay = !files.is_empty() && people > 0;
        if relay {
            app.relays.can_open(&self.user, id).map_err(Reject::bad)?;
        }
        // Paid for as it goes out: the text frame now, the files' frames as
        // full pieces would carry them (see `eph_piece` for smaller ones).
        let files_cost = match relay {
            true => ephemeral::sent_cost(files.iter().map(|(size, _)| *size)),
            false => 0,
        };
        let each = files_cost
            .saturating_add(content.len() as u64)
            .saturating_add(meta.map_or(0, str::len) as u64)
            .saturating_add(512);
        if !self.budgets.relay.take_n(each as f64 * reach as f64) {
            return Err(Reject::new(
                "rate_limited",
                "That is more than you may send to this many people right now.",
            ));
        }

        let msg = ServerMsg::Eph {
            e: Ephemeral {
                id: id.to_owned(),
                channel: channel.to_owned(),
                author: self.user.clone(),
                ts,
                ttl,
                content: content.to_owned(),
                meta: meta.map(str::to_owned),
                sig: sig.to_owned(),
                at: db::now_ms(),
            },
        };
        app.send_to_sessions(to.keys(), &msg);
        if relay {
            let paid = files_cost.saturating_mul(to.len() as u64);
            app.relays.open(
                id,
                ephemeral::Transfer::new(&self.user, self.session, channel, to, &files)
                    .prepaid(paid),
            );
        } else if !files.is_empty() && !to.is_empty() {
            // Only the sender's other connections have it: its files are
            // not coming, and they are told so at once.
            let end = ServerMsg::EphEnd {
                id: id.to_owned(),
                reason: "nobody",
            };
            app.send_to_sessions(to.keys(), &end);
        }
        app.send_to(
            self.session,
            &ServerMsg::EphSent {
                id: id.to_owned(),
                to: people,
                relay,
            },
        );
        Ok(())
    }

    /// A piece of a file of an ephemeral message: passed on to those it
    /// still may reach, and forgotten. Who may see the channel is asked
    /// again for every piece.
    fn eph_piece(&self, me: &Member, id: &str, file: u32, at: u64, data: String) -> Reply {
        use base64::Engine as _;
        let app = &self.app;
        let not_found = || Reject::not_found("Transfer");
        let Some((sender, channel, waiting)) = app
            .relays
            .with(id, |t| (t.session, t.channel.clone(), t.waiting))
        else {
            return Err(not_found());
        };
        if sender != self.session {
            return Err(not_found());
        }
        if waiting {
            return Err(Reject::bad("Wait for eph_ack before the next piece."));
        }
        if data.is_empty() || data.len() > ephemeral::PIECE.div_ceil(3) * 4 {
            return Err(Reject::bad("A piece is 1 byte to 192 KB."));
        }
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(&data)
            .map_err(|_| Reject::bad("A piece is base64."))?;
        if bytes.is_empty() || bytes.len() > ephemeral::PIECE {
            return Err(Reject::bad("A piece is 1 byte to 192 KB."));
        }

        // Still allowed to send there, and to whom it may still go.
        let allowed = active(me).is_ok()
            && !app.is_guest(me)
            && self
                .channel(me, &channel, ChannelKind::Text, Perm::Send)
                .is_ok_and(|c| c.kind == ChannelKind::Dm || app.can(me, Perm::Attach, &c))
            && self.dm_reachable(&channel).is_ok();
        if !allowed {
            if let Some(t) = app.relays.remove(id) {
                app.eph_end(id, &t, "access");
            }
            return Ok(());
        }
        let viewers = app.audience(&channel);
        let alive = app.sessions_of(&channel, &viewers);
        // Whoever has this much unread is sent no more of it. A transfer
        // waits for those it sends to, but each only for itself: without
        // this, many senders at once could each add a piece to one queue
        // until it is past what ends a connection.
        let full: Vec<SessionId> = app
            .relays
            .with(id, |t| {
                let full: Vec<SessionId> =
                    t.to.keys()
                        .copied()
                        .filter(|s| app.backlog_of(*s) > ephemeral::FULL)
                        .collect();
                t.to.retain(|s, _| !full.contains(s));
                full
            })
            .unwrap_or_default();
        if !full.is_empty() {
            let end = ServerMsg::EphEnd {
                id: id.to_owned(),
                reason: "behind",
            };
            app.send_to_sessions(&full, &end);
        }
        let Some((took, gone, serial)) = app.relays.with(id, |t| {
            let gone: Vec<SessionId> =
                t.to.keys()
                    .copied()
                    .filter(|s| !alive.contains_key(s))
                    .collect();
            t.to.retain(|s, _| alive.contains_key(s));
            let file = usize::try_from(file).unwrap_or(usize::MAX);
            let mut took = t.take(file, at, &bytes);
            // What goes out is paid for: a piece smaller than a full one
            // costs its frame all the same, and what the message paid for
            // does not cover that.
            let cost = ephemeral::piece_cost(data.len()).saturating_mul(t.to.len() as u64);
            if took.is_ok() && !t.pay(cost, |more| self.budgets.relay.take_n(more as f64)) {
                took = Err(ephemeral::Refused::Unpaid);
            }
            (took, gone, t.serial)
        }) else {
            return Err(not_found());
        };
        if !gone.is_empty() {
            let end = ServerMsg::EphEnd {
                id: id.to_owned(),
                reason: "access",
            };
            app.send_to_sessions(&gone, &end);
        }
        match took {
            Err(ephemeral::Refused::NoFile) => Err(Reject::bad("No such file in this message.")),
            Err(ephemeral::Refused::WrongOffset(got)) => {
                Err(Reject::bad(format!("That file is at byte {got}.")))
            }
            Err(ephemeral::Refused::Short) => Err(Reject::bad(
                "A piece is 192 KB long unless it ends its file.",
            )),
            Err(ephemeral::Refused::Damaged) => {
                if let Some(t) = app.relays.remove(id) {
                    app.eph_end(id, &t, "damaged");
                }
                Ok(())
            }
            // Taken, and then not paid for: it cannot go on.
            Err(ephemeral::Refused::Unpaid) => {
                if let Some(t) = app.relays.remove(id) {
                    app.eph_end(id, &t, "stalled");
                }
                Err(Reject::new(
                    "rate_limited",
                    "That is more than you may send to this many people right now.",
                ))
            }
            Ok(took) => {
                let to: Vec<SessionId> = app
                    .relays
                    .with(id, |t| t.to.keys().copied().collect())
                    .unwrap_or_default();
                app.send_to_sessions(
                    &to,
                    &ServerMsg::EphPiece {
                        id: id.to_owned(),
                        file,
                        at,
                        data,
                    },
                );
                if to.is_empty() {
                    if let Some(t) = app.relays.remove(id) {
                        app.eph_end(id, &t, "nobody");
                    }
                } else if took == ephemeral::Took::Done {
                    app.relays.remove(id);
                    app.send_to(self.session, &ServerMsg::EphAck { id: id.to_owned() });
                } else {
                    self.eph_go_on(id, serial);
                }
                Ok(())
            }
        }
    }

    /// Tells the sender to go on once those it sends to have caught up, or
    /// waited for long enough. `serial` keeps a later transfer under the
    /// same id out of it.
    fn eph_go_on(&self, id: &str, serial: u64) {
        let app = &self.app;
        if app.eph_caught_up(id, serial) == Some(true) {
            app.eph_go_on(id, serial);
            return;
        }
        app.relays.with_serial(id, serial, |t| t.waiting = true);
        let app = app.clone();
        let id = id.to_owned();
        tokio::spawn(async move {
            let until = tokio::time::Instant::now() + ephemeral::WAIT;
            loop {
                tokio::time::sleep(Duration::from_millis(100)).await;
                match app.eph_caught_up(&id, serial) {
                    None => return,
                    Some(true) => break,
                    Some(false) if tokio::time::Instant::now() >= until => break,
                    Some(false) => {}
                }
            }
            app.eph_go_on(&id, serial);
        });
    }

    /// Counts what a message or an edit is about to store against what the
    /// member may write in a day. Messages have a budget per second, which
    /// is no limit on what a patient client writes into the database; this
    /// is. Set by whoever runs the server (`--text-daily-kb`), not in the app.
    ///
    /// `rows`: what is stored for it, one row each: the message, the people
    /// it pings ("here" pings everyone online), a reaction, an entry in the
    /// audit log. A row takes room however little is written in it.
    fn count_text(&self, content: &str, meta: Option<&str>, rows: usize) -> Reply {
        let Some((day, bytes, most)) = self.text_charge(content, meta, rows) else {
            return Ok(());
        };
        if !self.app.db.count_text(&self.user, day, bytes, most)? {
            return Err(daily_limit());
        }
        Ok(())
    }

    /// What [`Self::count_text`] counts: the day, the bytes and the most a
    /// day may have. `None` where text is not limited.
    fn text_charge(
        &self,
        content: &str,
        meta: Option<&str>,
        rows: usize,
    ) -> Option<(i64, i64, i64)> {
        let most = self.app.cfg.text_daily_kb;
        if most == 0 {
            return None;
        }
        let most = i64::try_from(most.saturating_mul(1000)).unwrap_or(i64::MAX);
        let bytes = content
            .len()
            .saturating_add(meta.map_or(0, str::len))
            .saturating_add(rows.saturating_mul(ROW_COST));
        let bytes = i64::try_from(bytes).unwrap_or(i64::MAX);
        Some((db::now_ms() / 86_400_000, bytes, most))
    }

    /// Whether `me` may put these files into a message of `channel`: each
    /// is an upload of theirs that has not been used, of the size stated.
    fn check_files(&self, me: &Member, channel: &Channel, info: &MetaInfo) -> Reply {
        let app = &self.app;
        if channel.kind == ChannelKind::Dm {
            return Err(Reject::new(
                "no_files_in_dm",
                "Files cannot be sent in direct messages.",
            ));
        }
        if !app.can(me, Perm::Attach, channel) {
            return Err(Reject::forbidden());
        }
        if info.dir != "/" && !app.can(me, Perm::ManageMessages, channel) {
            return Err(Reject::forbidden());
        }
        // One `uploads` row backs one attachment, so no file twice. Two
        // different pictures can look the same in small, though.
        let mut seen = std::collections::HashSet::new();
        let twice = || Reject::bad("A file can be attached once only.");
        if !info.files.iter().all(|f| seen.insert(&f.h)) {
            return Err(twice());
        }
        let missing = || Reject::bad("A file of this message was not uploaded by you.");
        for f in &info.files {
            let Some((size, _)) = app.db.uploaded(&me.id, &f.h)? else {
                return Err(missing());
            };
            if i64::try_from(f.s).ok() != Some(size) {
                return Err(Reject::bad("The size of a file is not what was uploaded."));
            }
            if let Some(t) = &f.t {
                if seen.contains(t) {
                    return Err(twice());
                }
                let (size, mime) = app.db.thumbnail(&me.id, t)?.ok_or_else(missing)?;
                let small = || {
                    Reject::bad(format!(
                        "A thumbnail is a PNG, JPEG, GIF or WebP of at most 64 KB and \
                         {MAX_THUMB_SIDE} pixels a side."
                    ))
                };
                if size > MAX_THUMB || !mime.starts_with("image/") {
                    return Err(small());
                }
                // Everyone who sees the message is shown its thumbnail
                // unasked. 64 kB can unpack into a picture of any size, so
                // the size it states is read: the file is small enough to
                // read here, and one whose size cannot be read is none.
                let sides = 1..=MAX_THUMB_SIDE;
                let fits = std::fs::read(app.files.path(t))
                    .ok()
                    .and_then(|data| crate::media::picture(&data))
                    .is_some_and(|(_, w, h)| sides.contains(&w) && sides.contains(&h));
                if !fits {
                    return Err(small());
                }
            }
        }
        Ok(())
    }

    fn broadcast_member(&self, user: &str) -> Reply {
        if let Some(mut member) = self.app.db.user(user)? {
            member.online = self.app.is_online(user);
            self.app.broadcast(&ServerMsg::Member { member });
        }
        Ok(())
    }
}

/// How many sounds of their own each role may keep, as the owner set it.
fn sound_slots(app: &App) -> Result<SoundSlots> {
    let saved = app.db.meta("sound_slots")?;
    let numbers: Vec<u32> = saved
        .iter()
        .flat_map(|s| s.split(','))
        .filter_map(|n| n.parse().ok())
        .collect();
    Ok(match numbers[..] {
        [member, moderator, admin] => SoundSlots {
            member,
            moderator,
            admin,
        },
        _ => SoundSlots::default(),
    })
}

/// Name and role of a soundboard button, checked. A sound only the owner
/// may play would be a role nobody can pick for themselves, so admin is
/// the highest.
fn check_sound(name: &str, color: Option<&str>, role: Role) -> Reply<(String, Role)> {
    let name = clean_name(name, MAX_NAME_LEN)
        .ok_or_else(|| bad_name(name, "Sound names", MAX_NAME_LEN))?;
    check_color(color)?;
    if role > Role::Admin {
        return Err(Reject::bad("A sound is for members, moderators or admins."));
    }
    Ok((name, role))
}

/// An uploaded sound: its hash, media type and the file itself.
// ponytail: a sound of the soundboard comes the way a picture does: base64
// in one frame, no larger than a picture (`MAX_AVATAR_LEN`), kept as a row
// beside the pictures and outside the quota for files. Longer sounds
// belong on the upload path of files (tickets, the store on disk, the
// quota).
fn check_sound_file(base64: &str) -> Reply<(String, &'static str, Vec<u8>)> {
    // An MP4 is looked into: what its tracks ask a decoder for is what
    // every member's client is asked for when the pad is pressed. So are a
    // WebM and a WAV: what their elements and chunks state has to be there
    // (R2-18-1).
    let sound = |data: &[u8]| {
        crate::media::audio(data).filter(|mime| match *mime {
            "audio/mp4" => crate::media::mp4_sound_fits(data),
            "audio/webm" => crate::media::webm_sound_fits(data),
            "audio/wav" => crate::media::wav_sound_fits(data),
            _ => true,
        })
    };
    check_inline_file(base64, sound, || {
        Reject::bad(format!(
            "A sound is an MP3, OGG, WAV, FLAC, M4A or WebM file of at most {} KB.",
            MAX_AVATAR_LEN / 1024
        ))
    })
}

/// An uploaded picture: its hash, media type and the file itself, if it is
/// a PNG, JPEG or GIF of acceptable size.
fn check_image(base64: &str) -> Reply<(String, &'static str, Vec<u8>)> {
    let sides = 1..=MAX_AVATAR_SIDE;
    let picture = |data: &[u8]| {
        crate::media::probe(data)
            .filter(|(_, w, h)| sides.contains(w) && sides.contains(h))
            .map(|(mime, _, _)| mime)
    };
    check_inline_file(base64, picture, || {
        Reject::bad(format!(
            "A picture is a PNG, JPEG or GIF of at most {} KB and {MAX_AVATAR_SIDE} pixels a side.",
            MAX_AVATAR_LEN / 1024
        ))
    })
}

/// The picture behind a card: a PNG, JPEG or GIF that is a wide band, at
/// least twice and at most four times as wide as it is high, so that
/// every client can show what it is handed.
fn check_card(base64: &str) -> Reply<(String, &'static str, Vec<u8>)> {
    let band = |data: &[u8]| {
        crate::media::probe(data)
            .filter(|(_, w, h)| {
                let (w, h) = (u64::from(*w), u64::from(*h));
                (1..=u64::from(MAX_CARD_WIDTH)).contains(&w)
                    && (1..=u64::from(MAX_CARD_HEIGHT)).contains(&h)
                    && w >= 2 * h
                    && w <= 4 * h
            })
            .map(|(mime, _, _)| mime)
    };
    check_inline_file(base64, band, || {
        Reject::bad(format!(
            "A card's picture is a PNG, JPEG or GIF of at most {} KB, at most \
             {MAX_CARD_WIDTH} by {MAX_CARD_HEIGHT} pixels, two to four times as wide as high.",
            MAX_CARD_LEN / 1024
        ))
    })
}

/// Goes on with a purge that did not fit into one batch (fix-05, R03-4):
/// one batch per turn, each in a transaction of its own and told to
/// everyone as it is done, until nothing of the window is left. A batch
/// that fails ends it; the moderator can ban with a purge again. A
/// restart ends it too: it is not written down.
fn purge_on(app: Arc<App>, user: String, by: String, cutoff: i64, upto: i64) {
    tokio::spawn(async move {
        let mut upto = upto;
        loop {
            // Others get their turn between two batches.
            tokio::task::yield_now().await;
            let _turn = app.turn().await;
            let purge = match app.db.purge_more(&user, &by, cutoff, upto) {
                Ok(purge) => purge,
                Err(e) => {
                    tracing::warn!("a purge stopped: {e:#}");
                    return;
                }
            };
            app.files.remove(&app.db, &purge.gone);
            if purge.purged > 0 {
                app.broadcast(&ServerMsg::Purged {
                    user: user.clone(),
                    since_seq: purge.since_seq,
                });
            }
            if !purge.more {
                return;
            }
            upto = purge.since_seq;
        }
    });
}

/// Today, as the days of cases are counted: the UTC day.
fn today() -> i64 {
    db::now_ms().div_euclid(86_400_000)
}

/// A file that came as base64 inside a frame: its hash, its media type as
/// `kind` finds it, and the file itself. If it is too large, not base64 or
/// nothing `kind` knows, `refuse` says what would have been taken.
fn check_inline_file(
    base64: &str,
    kind: impl FnOnce(&[u8]) -> Option<&'static str>,
    refuse: impl Fn() -> Reject,
) -> Reply<(String, &'static str, Vec<u8>)> {
    use base64::Engine as _;
    use sha2::Digest as _;
    if base64.len() > MAX_AVATAR_LEN / 3 * 4 + 4 {
        return Err(refuse());
    }
    let data = base64::engine::general_purpose::STANDARD
        .decode(base64)
        .map_err(|_| refuse())?;
    match kind(&data) {
        Some(mime) if data.len() <= MAX_AVATAR_LEN => {
            Ok((hex::encode(sha2::Sha256::digest(&data)), mime, data))
        }
        _ => Err(refuse()),
    }
}

/// Whether a moderator is shown an entry of the audit log: what was done
/// to people always, what was done in or to a channel if they can see it
/// (`seen`), and nothing else: not the server's default lists, not groups,
/// and not what was logged before entries said which channel they are
/// about.
fn audit_shown(entry: &AuditEntry, seen: &std::collections::HashSet<String>) -> bool {
    // What is about a channel is for who may see the channel.
    if let Some(channel) = &entry.scope {
        return seen.contains(channel);
    }
    let Ok(act) = serde_json::from_str::<serde_json::Value>(&entry.act) else {
        return false;
    };
    match act["k"].as_str() {
        Some(
            "leave" | "role" | "timeout" | "kick" | "ban" | "unban" | "voice_mute" | "voice_kick"
            | "invite_create" | "invite_revoke",
        ) => true,
        Some("message_delete") => act["channel"].as_str().is_some_and(|c| seen.contains(c)),
        _ => false,
    }
}

fn require(me: &Member, role: Role) -> Reply {
    if me.role < role {
        return Err(Reject::forbidden());
    }
    Ok(())
}

const MB: u64 = 1_000_000;

/// The day's text is used up; see [`Conn::count_text`].
fn daily_limit() -> Reject {
    Reject::new(
        "daily_limit",
        "You have written as much as you may today. Try again tomorrow.",
    )
}

/// What ends the transaction of an action the day has no room for.
#[derive(Debug)]
struct DailyLimit;

impl std::fmt::Display for DailyLimit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("daily limit")
    }
}

impl std::error::Error for DailyLimit {}

/// Someone who is timed out may read, not take part.
fn active(me: &Member) -> Reply {
    if me.muted_until.is_some() {
        return Err(Reject::new(
            "timed_out",
            "You are timed out and cannot do that right now.",
        ));
    }
    Ok(())
}

fn check_color(color: Option<&str>) -> Reply {
    match color {
        Some(c) if !(c.len() == 7 && c.starts_with('#') && auth::is_hex(&c[1..], 6)) => {
            Err(Reject::bad("Colours look like #a1b2c3."))
        }
        _ => Ok(()),
    }
}

/// Reasons are shown to the person concerned and kept in the audit log.
fn check_reason(reason: Option<&str>) -> Reply {
    match reason {
        Some(r)
            if r.chars().count() > MAX_REASON_LEN
                || r.chars().any(|c| c.is_control() || is_deceptive(c)) =>
        {
            Err(Reject::bad("Reasons are at most 200 characters."))
        }
        _ => Ok(()),
    }
}

/// The line a poke carries is shown to its receiver on its own, as from
/// its sender: one line, nothing that turns it around. Like a reason, it
/// keeps what belongs to writing (joiners, direction marks). It is signed,
/// so it is refused rather than mended.
fn check_poke_text(text: &str) -> Reply {
    if text.chars().count() > MAX_POKE_LEN
        || text.chars().any(|c| c.is_control() || is_deceptive(c))
    {
        return Err(Reject::bad(format!(
            "A poke says at most {MAX_POKE_LEN} characters on one line."
        )));
    }
    Ok(())
}

/// A camera's still, as it is passed on: base64 of a small JPEG
/// ([`schatter_proto::still_ok`]), in the one spelling the server's own
/// encoder gives it. It is not decoded any further.
fn check_still(base64: String) -> Result<String, Reject> {
    use base64::Engine as _;
    let refused = || {
        Reject::bad(format!(
            "A still is a JPEG of at most {} KB and {MAX_STILL_SIDE} pixels a side.",
            MAX_STILL_LEN / 1024
        ))
    };
    if base64.len() > MAX_STILL_LEN.div_ceil(3) * 4 {
        return Err(refused());
    }
    base64::engine::general_purpose::STANDARD
        .decode(&base64)
        .ok()
        .filter(|data| schatter_proto::still_ok(data))
        .map(|_| base64)
        .ok_or_else(refused)
}

/// What a sharer says their screen shows, as it is passed on: trimmed, and
/// none when nothing is left. It stands beside their name for everyone who
/// sees the channel, so it is one line of at most [`MAX_SCREEN_TITLE`]
/// characters with nothing that turns it around and something in it to read
/// ([`schatter_proto::screen_title_ok`]). As sent it is at most four bytes for each
/// character it may have, white space included.
fn clean_screen_title(title: Option<&str>) -> Result<Option<String>, Reject> {
    let Some(title) = title else {
        return Ok(None);
    };
    let refused = || {
        Reject::bad(format!(
            "A share's title is one line of at most {MAX_SCREEN_TITLE} characters."
        ))
    };
    if title.len() > MAX_SCREEN_TITLE.saturating_mul(4) {
        return Err(refused());
    }
    let title = title.trim();
    if title.is_empty() {
        return Ok(None);
    }
    if title.chars().all(|c| c.is_whitespace() || is_invisible(c)) {
        return Err(Reject::bad("A share's title needs something to read."));
    }
    if !schatter_proto::screen_title_ok(title) {
        return Err(refused());
    }
    Ok(Some(title.to_owned()))
}

/// A time a client names (unix ms): the author's clock in what they sign,
/// or when something is to end. Whatever passes is a date every client can
/// show and a number none of them rounds, so a signature the server
/// accepted also verifies for them.
fn valid_time(ts: i64) -> bool {
    (0..=MAX_TIME_MS).contains(&ts)
}

fn check_ts(ts: i64) -> Reply {
    if !valid_time(ts) {
        return Err(Reject::bad("Invalid timestamp."));
    }
    Ok(())
}

/// A message needs text unless it carries files.
fn check_content(content: &str, has_files: bool) -> Reply {
    if content.trim().is_empty() && !has_files {
        return Err(Reject::bad("Message is empty."));
    }
    if content.chars().count() > MAX_CONTENT_LEN || content.contains('\0') {
        return Err(Reject::bad("Message is too long."));
    }
    Ok(())
}

/// The text of a message or an edit, in the clear or sealed.
fn check_text(content: &str, info: &MetaInfo, of: &Channel) -> Reply {
    if !info.enc {
        return check_content(content, !info.files.is_empty());
    }
    if of.kind != ChannelKind::Dm && !is_enc_channel(&of.id) {
        return Err(not_sealed_here());
    }
    check_sealed(content)
}

/// What the `meta` of a message in `of` says. In an encrypted channel it
/// has to be there, says under which keys the text is sealed and what it
/// answers, and nothing else.
fn read_meta(of: &Channel, meta: Option<&str>) -> Reply<(MetaInfo, Option<Outer>)> {
    if !is_enc_channel(&of.id) {
        let info = meta.map(check_meta).transpose()?.unwrap_or_default();
        return Ok((info, None));
    }
    let outer = read_sealed(meta)?;
    let info = MetaInfo {
        re: outer.re.clone(),
        enc: true,
        ..MetaInfo::default()
    };
    Ok((info, Some(outer)))
}

fn read_sealed(meta: Option<&str>) -> Reply<Outer> {
    meta.filter(|meta| meta.len() <= MAX_META_LEN && auth::one_line(meta))
        .and_then(Outer::read)
        .ok_or_else(|| {
            Reject::bad("In this channel a message is sealed, and says under which keys.")
        })
}

/// In a channel nobody could open it: only two people have a key between
/// them.
fn not_sealed_here() -> Reject {
    Reject::bad("Only direct messages can be sealed.")
}

/// A sealed text: base64 in its one spelling, of one of the lengths there
/// are. What is inside is nothing this server can know.
fn check_sealed(content: &str) -> Reply {
    use base64::Engine as _;
    let bytes = (content.len() <= schatter_proto::MAX_SEALED_LEN)
        .then(|| {
            base64::engine::general_purpose::STANDARD
                .decode(content)
                .ok()
        })
        .flatten();
    if !bytes.is_some_and(|b| schatter_proto::sealed_len_ok(b.len())) {
        return Err(Reject::bad("That is not a sealed message."));
    }
    Ok(())
}

/// Files of a channel listed at once: one frame, which has to stay far
/// below what a connection may have queued.
const MAX_FILES_LIST: usize = 2000;

/// Bytes a thumbnail may have, and pixels a side: twice what the clients
/// here make theirs.
const MAX_THUMB: i64 = 64 * 1024;
const MAX_THUMB_SIDE: u32 = 1024;

/// One of the files `meta` says the message carries.
#[derive(Debug, PartialEq)]
struct MetaFile {
    h: String,
    n: String,
    s: u64,
    t: Option<String>,
}

/// What `meta` says that the server acts on.
#[derive(Debug, PartialEq)]
struct MetaInfo {
    /// Id of the message this one replies to.
    re: Option<String>,
    /// Members it pings.
    at: Vec<String>,
    /// Pings everyone who can see the channel / everyone online.
    all: bool,
    here: bool,
    files: Vec<MetaFile>,
    /// Folder the files start in.
    dir: String,
    /// Seconds after which the files go by themselves.
    ttl: Option<i64>,
    /// Commands a bot offers as buttons under the message.
    cmds: Vec<String>,
    /// The text is sealed: only its two people can open it.
    enc: bool,
}

impl Default for MetaInfo {
    fn default() -> Self {
        MetaInfo {
            re: None,
            at: Vec::new(),
            all: false,
            here: false,
            files: Vec::new(),
            dir: "/".to_owned(),
            ttl: None,
            cmds: Vec::new(),
            enc: false,
        }
    }
}

/// A file or folder name: 1 to `max` bytes, no `/`, `\` or control
/// characters, nothing that turns the text around (a name that reads
/// `photo.jpg` must not end in `.exe` written backwards), not `.` or `..`.
fn valid_name(s: &str, max: usize) -> bool {
    (1..=max).contains(&s.len())
        && s != "."
        && s != ".."
        && !s
            .chars()
            .any(|c| c == '/' || c == '\\' || c.is_control() || is_deceptive(c))
}

pub fn valid_file_name(s: &str) -> bool {
    valid_name(s, 255)
}

/// `/`, or `/` and one to eight names of at most 64 bytes joined by `/`.
pub fn valid_folder(s: &str) -> bool {
    match s.strip_prefix('/') {
        Some("") => true,
        Some(rest) => {
            let mut names = rest.split('/');
            names.clone().count() <= 8 && names.all(|n| valid_name(n, 64))
        }
        None => false,
    }
}

fn check_file(v: &serde_json::Value) -> Reply<MetaFile> {
    use serde_json::Value;
    let bad = || Reject::bad("Invalid file in the message metadata.");
    let Value::Object(f) = v else {
        return Err(bad());
    };
    let text = |key: &str| f.get(key).and_then(Value::as_str);
    let h = text("h").filter(|h| auth::is_hex(h, 64)).ok_or_else(bad)?;
    let n = text("n").filter(|n| valid_file_name(n)).ok_or_else(bad)?;
    let s = f
        .get("s")
        .and_then(Value::as_u64)
        .filter(|s| *s > 0)
        .ok_or_else(bad)?;
    let t = match f.get("t") {
        None => None,
        Some(Value::String(t)) if auth::is_hex(t, 64) => Some(t.clone()),
        Some(_) => return Err(bad()),
    };
    // Shown by every client and never trusted, so only its size is checked.
    if !text("m").is_some_and(|m| (1..=100).contains(&m.len())) {
        return Err(bad());
    }
    let side = |key: &str| match f.get(key) {
        None => Ok(false),
        Some(v) if v.as_u64().is_some_and(|n| (1..=65535).contains(&n)) => Ok(true),
        Some(_) => Err(bad()),
    };
    if side("w")? != side("ht")? {
        return Err(bad());
    }
    if f.get("sp").is_some_and(|sp| sp != &Value::Bool(true)) {
        return Err(bad());
    }
    Ok(MetaFile {
        h: h.to_owned(),
        n: n.to_owned(),
        s,
        t,
    })
}

/// Size and SHA-256 of a file of an ephemeral message.
type EphFile = (u64, [u8; 32]);

/// The `meta` of an ephemeral message: `{"files":[...]}` and nothing else,
/// each file with its name, size, SHA-256, type and maybe `sp`. Of one that
/// is sealed, `"enc":1` and maybe files, each with the size and the SHA-256
/// of what goes over the wire and nothing else. Returns size and hash of
/// each, and whether it is sealed.
fn check_eph_meta(meta: &str) -> Reply<(Vec<EphFile>, bool)> {
    use serde_json::Value;
    let bad = || Reject::bad("Invalid file in the message metadata.");
    if meta.len() > MAX_META_LEN || !auth::one_line(meta) {
        return Err(Reject::bad("Invalid message metadata."));
    }
    let map: serde_json::Map<String, Value> = serde_json::from_str(meta)
        .map_err(|_| Reject::bad("Message metadata must be a JSON object."))?;
    let sealed = check_enc(&map, &["files"])?;
    if sealed && !map.contains_key("files") {
        return Ok((Vec::new(), true));
    }
    if map.keys().any(|k| k != "files" && k != "enc") {
        return Err(Reject::bad("Invalid message metadata."));
    }
    let Some(Value::Array(list)) = map.get("files") else {
        return Err(Reject::bad("Invalid message metadata."));
    };
    if !(1..=FILES_PER_MSG).contains(&list.len()) {
        return Err(Reject::bad("A message carries 1 to 10 files."));
    }
    let mut out = Vec::with_capacity(list.len());
    let mut total: u64 = 0;
    for f in list {
        let Value::Object(f) = f else {
            return Err(bad());
        };
        if f.keys().any(|k| match k.as_str() {
            "s" | "h" => false,
            "n" | "m" | "sp" => sealed,
            _ => true,
        }) {
            return Err(bad());
        }
        let text = |key: &str| f.get(key).and_then(Value::as_str);
        let h = text("h").filter(|h| auth::is_hex(h, 64)).ok_or_else(bad)?;
        if !sealed {
            text("n").filter(|n| valid_file_name(n)).ok_or_else(bad)?;
            // Shown by every client and never trusted, so only its size is checked.
            text("m")
                .filter(|m| (1..=100).contains(&m.len()))
                .ok_or_else(bad)?;
        }
        let s = f
            .get("s")
            .and_then(Value::as_u64)
            .filter(|s| *s > 0)
            .ok_or_else(bad)?;
        if f.get("sp").is_some_and(|sp| sp != &Value::Bool(true)) {
            return Err(bad());
        }
        total = total.checked_add(s).ok_or_else(bad)?;
        let mut hash = [0u8; 32];
        hex::decode_to_slice(h, &mut hash).map_err(|_| bad())?;
        // Clients tell files apart by their hash.
        if out.iter().any(|(_, other)| *other == hash) {
            return Err(Reject::bad("A file can be attached once only."));
        }
        out.push((s, hash));
    }
    if total > ephemeral::MAX_BYTES {
        return Err(Reject::bad(
            "The files of an ephemeral message are at most 8 MB together.",
        ));
    }
    Ok((out, sealed))
}

/// `meta` is stored and passed on byte for byte; it is only checked here.
fn check_meta(meta: &str) -> Reply<MetaInfo> {
    use serde_json::Value;
    if meta.len() > MAX_META_LEN || !auth::one_line(meta) {
        return Err(Reject::bad("Invalid message metadata."));
    }
    let map: serde_json::Map<String, Value> = serde_json::from_str(meta)
        .map_err(|_| Reject::bad("Message metadata must be a JSON object."))?;
    let re = match map.get("re") {
        None => None,
        Some(Value::String(id)) if valid_id(id) => Some(id.clone()),
        Some(_) => return Err(Reject::bad("Invalid reply target.")),
    };
    let at = match map.get("at") {
        None => Vec::new(),
        Some(Value::Array(ids)) if ids.len() <= MAX_MENTIONS => ids
            .iter()
            .map(|id| match id {
                Value::String(id) if auth::is_hex(id, 64) => Ok(id.clone()),
                _ => Err(Reject::bad("Invalid mention.")),
            })
            .collect::<Reply<_>>()?,
        Some(_) => return Err(Reject::bad("Too many mentions.")),
    };
    let flag = |key: &str| match map.get(key) {
        None | Some(Value::Bool(false)) => Ok(false),
        Some(Value::Bool(true)) => Ok(true),
        Some(_) => Err(Reject::bad("Invalid message metadata.")),
    };
    let files = match map.get("files") {
        None => Vec::new(),
        Some(Value::Array(list)) if (1..=FILES_PER_MSG).contains(&list.len()) => {
            list.iter().map(check_file).collect::<Reply<_>>()?
        }
        Some(_) => return Err(Reject::bad("A message carries 1 to 10 files.")),
    };
    let dir = match map.get("dir") {
        None => "/",
        Some(Value::String(dir)) if valid_folder(dir) => dir,
        Some(_) => return Err(Reject::bad("Invalid folder.")),
    };
    let ttl = match map.get("ttl") {
        None => None,
        // Only of files: a message itself stays.
        Some(v) => match v.as_i64() {
            Some(secs) if !files.is_empty() && FILES_TTL.contains(&secs) => Some(secs),
            _ => {
                return Err(Reject::bad(
                    "Files can be kept for one minute to thirty days, or for good.",
                ));
            }
        },
    };
    let cmds = match map.get("cmds") {
        None => Vec::new(),
        Some(Value::Array(list)) if (1..=MAX_COMMANDS).contains(&list.len()) => {
            let mut cmds: Vec<String> = Vec::with_capacity(list.len());
            for cmd in list {
                match cmd {
                    Value::String(cmd) if command_ok(cmd) && !cmds.contains(cmd) => {
                        cmds.push(cmd.clone());
                    }
                    _ => return Err(Reject::bad("Invalid command.")),
                }
            }
            cmds
        }
        Some(_) => {
            return Err(Reject::bad(format!(
                "A message offers 1 to {MAX_COMMANDS} commands."
            )));
        }
    };
    Ok(MetaInfo {
        re,
        at,
        all: flag("all")?,
        here: flag("here")?,
        files,
        dir: dir.to_owned(),
        ttl,
        cmds,
        enc: check_enc(&map, &["re"])?,
    })
}

/// Whether `meta` says that the text is sealed, in the form this server
/// knows. Beside it stands only what the server has to see: everything
/// else goes inside.
fn check_enc(map: &serde_json::Map<String, serde_json::Value>, beside: &[&str]) -> Reply<bool> {
    match map.get("enc") {
        None => Ok(false),
        Some(v)
            if v.as_u64() == Some(DM_ENC.into())
                && map
                    .keys()
                    .all(|k| k == "enc" || beside.contains(&k.as_str())) =>
        {
            Ok(true)
        }
        Some(_) => Err(Reject::bad("Invalid metadata of a sealed message.")),
    }
}

/// Only a bot's messages offer commands: a button under a person's words
/// would be a way to have others say things.
fn may_offer(me: &Member, info: &MetaInfo) -> Reply {
    if !info.cmds.is_empty() && !me.bot {
        return Err(Reject::new("forbidden", "Only bots can offer commands."));
    }
    Ok(())
}

/// Whether `s` is made of emoji only: short, and every code point from the
/// emoji blocks or one of the joiners and modifiers that build sequences.
/// Without an emoji database this admits a few sequences that mean nothing,
/// which is harmless, and keeps text out.
fn is_emoji(s: &str) -> bool {
    let keycap = s.contains('\u{20E3}');
    !s.is_empty()
        && s.len() <= 32
        && s.chars()
            .any(|c| !matches!(c, '\u{200D}' | '\u{FE0F}' | '\u{20E3}'))
        && s.chars().all(|c| {
            matches!(c as u32,
                0x200D | 0xFE0F | 0x20E3 | 0xA9 | 0xAE | 0x203C | 0x2049 | 0x2122 | 0x2139
                | 0x2190..=0x21FF | 0x2300..=0x23FF | 0x2460..=0x24FF | 0x25A0..=0x27BF
                | 0x2900..=0x297F | 0x2B00..=0x2BFF | 0x3030 | 0x303D | 0x3297 | 0x3299
                | 0x1F000..=0x1FAFF | 0xE0020..=0xE007F)
                || (keycap && matches!(c, '0'..='9' | '#' | '*'))
        })
}

/// What someone is told whose name ([`clean_name`]) was not taken: the
/// reason that holds, and not the length where the length is fine. An
/// invisible character is the reason a person cannot see for themselves:
/// an emoji made of several joined ones, or a script that writes with
/// joiners, holds characters that are refused in names because they can
/// make one name read as another. `what` is whose name: "Channel names".
fn bad_name(given: &str, what: &str, max: usize) -> Reject {
    let unseen = |c: char| c.is_control() || is_invisible(c);
    if given.trim().chars().any(unseen) {
        Reject::bad(format!(
            "{what} cannot contain invisible characters (some emoji and some scripts have them)."
        ))
    } else {
        Reject::bad(format!("{what} must be 1–{max} characters."))
    }
}

/// Trims and validates a human-chosen name. Rejects control characters.
fn clean_name(name: &str, max: usize) -> Option<String> {
    let name = name.trim();
    let len = name.chars().count();
    if len == 0 || len > max || name.chars().any(|c| c.is_control() || is_invisible(c)) {
        return None;
    }
    Some(name.to_owned())
}

/// Characters that make text read as something else: overrides and
/// isolates of the writing direction, and separators that break a line
/// without being a control character. Kept out of everything shown on one
/// line that someone else has to trust: topics, reasons, file names.
///
/// Much less than [`is_invisible`], on purpose. Joiners and non-joiners
/// are part of writing Persian and of many emoji, a soft hyphen comes with
/// pasted text, and a file is called what its owner called it.
fn is_deceptive(c: char) -> bool {
    matches!(c,
        '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{2028}' | '\u{2029}')
}

/// Compares secrets without revealing through timing where they differ.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
#[path = "fanout_bench.rs"]
mod fanout_bench;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_trimmed_and_validated() {
        assert_eq!(clean_name("  Ada  ", 32).as_deref(), Some("Ada"));
        assert_eq!(clean_name("   ", 32), None);
        assert_eq!(clean_name("a\nb", 32), None);
        // Right-to-left override and zero-width space: spoofing tools.
        assert_eq!(clean_name("admin\u{202E}nimda", 32), None);
        assert_eq!(clean_name("Oli\u{200B}via", 32), None);
        assert_eq!(clean_name(&"x".repeat(33), 32), None);
        assert!(clean_name(&"ü".repeat(32), 32).is_some());
    }

    #[test]
    fn what_cannot_be_seen_is_in_no_name() {
        // Fillers that are letters to Unicode and nothing to the eye.
        for blank in ["\u{3164}", "\u{2800}\u{2800}", "\u{115F}", "a\u{2028}b"] {
            assert_eq!(clean_name(blank, 32), None, "{blank:?}");
        }
        // A file that reads `photo.jpg` and is `photo<override>gpj.exe`.
        assert!(valid_file_name("photo.jpg"));
        assert!(!valid_file_name("photo\u{202E}gpj.exe"));
        assert!(!valid_folder("/maps\u{2066}"));
        // What belongs to writing stays: a non-joiner in Persian, the
        // joiner inside an emoji, a soft hyphen.
        for fine in [
            "می\u{200C}خواهم.txt",
            "👨\u{200D}👩\u{200D}👧.png",
            "co\u{00AD}op.pdf",
        ] {
            assert!(valid_file_name(fine), "{fine}");
        }
        // The reason is shown to whoever was removed.
        assert!(check_reason(Some("spam")).is_ok());
        assert!(check_reason(Some("spam\u{202E}")).is_err());
    }

    #[test]
    fn a_share_s_title_is_trimmed_and_held_to_one_short_line() {
        let clean = |t: &str| clean_screen_title(Some(t)).map_err(|_| ());
        assert_eq!(clean_screen_title(None).map_err(|_| ()), Ok(None));
        // Nothing, and nothing but white space, is no title.
        for none in ["", " ", "\u{3000} \u{a0}"] {
            assert_eq!(clean(none), Ok(None), "{none:?}");
        }
        assert_eq!(clean("  Factorio \u{3000}"), Ok(Some("Factorio".into())));
        // What belongs to writing stays, as in a topic.
        for fine in [
            "می\u{200C}خواهم",
            "👨\u{200D}👩\u{200D}👧 zu Hause",
            "Notizen \u{2013} Editor",
            "שלום\u{200F}!",
        ] {
            assert_eq!(clean(fine), Ok(Some(fine.to_owned())), "{fine:?}");
        }
        // Sixty-four characters, whatever their bytes; not one more.
        assert!(matches!(clean(&"x".repeat(64)), Ok(Some(_))));
        assert!(matches!(clean(&"🦀".repeat(64)), Ok(Some(_))));
        assert_eq!(clean(&"x".repeat(65)), Err(()));
        assert_eq!(clean(&"🦀".repeat(65)), Err(()));
        // As sent, 256 bytes: white space around it counts.
        assert!(matches!(
            clean(&format!("{}x", " ".repeat(255))),
            Ok(Some(_))
        ));
        assert_eq!(clean(&format!("{}x", " ".repeat(256))), Err(()));
        assert_eq!(clean(&" ".repeat(257)), Err(()));
        for bad in [
            // More than one line, or what a terminal would act on.
            "two\nlines",
            "a\rb",
            "a\tb",
            "a\0b",
            "a\u{1b}[2Jb",
            "a\u{7f}b",
            "a\u{85}b",
            "a\u{2028}b",
            "a\u{2029}b",
            // What turns the line around: `Mia is showing: exe.jpg`.
            "gpj.\u{202E}exe",
            "a\u{202A}b",
            "a\u{202B}b",
            "a\u{202C}b",
            "a\u{202D}b",
            "a\u{2066}b",
            "a\u{2067}b",
            "a\u{2068}b",
            "a\u{2069}b",
            // What shows nothing: "is showing:" and then nothing.
            "\u{200B}",
            "\u{2800}\u{3164}",
            "\u{200D} \u{FEFF}",
        ] {
            assert_eq!(clean(bad), Err(()), "{bad:?}");
        }
    }

    #[test]
    fn a_moderator_reads_of_people_and_of_channels_they_see() {
        let seen: std::collections::HashSet<String> = ["open".to_owned()].into();
        let entry = |act: &str, scope: Option<&str>| AuditEntry {
            seq: 1,
            id: "id".into(),
            actor: "a".into(),
            ts: 1,
            at: 1,
            act: act.into(),
            sig: None,
            scope: scope.map(str::to_owned),
        };
        assert!(audit_shown(
            &entry(r#"{"k":"kick","user":"u"}"#, None),
            &seen
        ));
        assert!(audit_shown(
            &entry(r#"{"k":"file_delete"}"#, Some("open")),
            &seen
        ));
        assert!(!audit_shown(
            &entry(r#"{"k":"file_delete"}"#, Some("closed")),
            &seen
        ));
        assert!(!audit_shown(
            &entry(r#"{"k":"channel_update"}"#, Some("closed")),
            &seen
        ));
        // The server's default lists and groups are the admins' business.
        assert!(!audit_shown(
            &entry(r#"{"k":"acl_set","channel":""}"#, None),
            &seen
        ));
        assert!(!audit_shown(&entry(r#"{"k":"group_create"}"#, None), &seen));
        // Entries from before they said which channel they are about.
        assert!(!audit_shown(&entry(r#"{"k":"file_move"}"#, None), &seen));
        assert!(audit_shown(
            &entry(r#"{"k":"message_delete","channel":"open"}"#, None),
            &seen
        ));
        assert!(!audit_shown(&entry("not json", None), &seen));
    }

    #[test]
    fn meta_is_a_json_object_on_one_line() {
        assert_eq!(check_meta("{}").ok(), Some(MetaInfo::default()));
        assert!(check_meta(r#"{"x":[1,{"y":null}]}"#).is_ok());
        assert!(check_meta("[]").is_err());
        assert!(check_meta("").is_err());
        assert!(check_meta("{\n}").is_err());
        let long = format!(r#"{{"x":"{}"}}"#, "a".repeat(MAX_META_LEN));
        assert!(check_meta(&long).is_err());

        let user = "ab".repeat(32);
        let meta = format!(r#"{{"re":"0123456789abcdefghij","at":["{user}"],"all":true}}"#);
        let info = check_meta(&meta).ok().unwrap();
        assert_eq!(info.re.as_deref(), Some("0123456789abcdefghij"));
        assert_eq!(info.at, std::slice::from_ref(&user));
        assert!(info.all && !info.here);
        assert!(check_meta(r#"{"re":7}"#).is_err());
        assert!(check_meta(r#"{"at":["short"]}"#).is_err());
        assert!(check_meta(r#"{"here":"yes"}"#).is_err());
        let many = vec![format!("\"{user}\""); MAX_MENTIONS + 1].join(",");
        assert!(check_meta(&format!(r#"{{"at":[{many}]}}"#)).is_err());
    }

    #[test]
    fn meta_files_and_folders_are_checked() {
        let h = "ab".repeat(32);
        let t = "cd".repeat(32);
        let one = |file: &str| check_meta(&format!(r#"{{"files":[{file}]}}"#));
        let info = check_meta(
            &format!(
                r#"{{"files":[{{"h":"{h}","n":"holiday.jpg","s":482113,"m":"image/jpeg",
               "w":2048,"ht":1536,"t":"{t}","sp":true}}],"dir":"/maps"}}"#
            )
            .replace('\n', ""),
        )
        .ok()
        .unwrap();
        assert_eq!(info.dir, "/maps");
        assert_eq!(
            info.files,
            [MetaFile {
                h: h.clone(),
                n: "holiday.jpg".into(),
                s: 482113,
                t: Some(t.clone())
            }]
        );
        assert_eq!(check_meta("{}").ok().unwrap().dir, "/");
        assert!(one(&format!(r#"{{"h":"{h}","n":"a","s":1,"m":"x"}}"#)).is_ok());

        let bad = |file: String| assert!(one(&file).is_err(), "{file}");
        bad(r#"{"h":"abc","n":"a","s":1,"m":"x"}"#.to_string());
        bad(format!(r#"{{"h":"{h}","n":"a","s":1,"m":"x","t":"zz"}}"#));
        for n in ["a/b", "..", ".", "", r"a\\b", r"a\nb", &"x".repeat(256)] {
            bad(format!(r#"{{"h":"{h}","n":"{n}","s":1,"m":"x"}}"#));
        }
        bad(format!(r#"{{"h":"{h}","n":"a","s":0,"m":"x"}}"#));
        bad(format!(r#"{{"h":"{h}","n":"a","s":1,"m":"x","w":5}}"#));
        bad(format!(
            r#"{{"h":"{h}","n":"a","s":1,"m":"x","w":0,"ht":5}}"#
        ));
        bad(format!(r#"{{"h":"{h}","n":"a","s":1,"m":"x","sp":1}}"#));
        // The type is required: shown by every client, so never missing.
        bad(format!(r#"{{"h":"{h}","n":"a","s":1}}"#));
        for m in [r#""""#, "5", "null", &format!(r#""{}""#, "x".repeat(101))] {
            bad(format!(r#"{{"h":"{h}","n":"a","s":1,"m":{m}}}"#));
        }
        assert!(
            one(&format!(
                r#"{{"h":"{h}","n":"a","s":1,"m":"{}"}}"#,
                "x".repeat(100)
            ))
            .is_ok()
        );
        assert!(check_meta(r#"{"files":[]}"#).is_err());
        let file = format!(r#"{{"h":"{h}","n":"a","s":1,"m":"x"}}"#);
        let many = |n: usize| format!(r#"{{"files":[{}]}}"#, vec![file.as_str(); n].join(","));
        assert!(check_meta(&many(10)).is_ok());
        assert!(check_meta(&many(11)).is_err());

        let dir = |d: &str| check_meta(&format!(r#"{{"files":[{file}],"dir":"{d}"}}"#));
        for ok in ["/", "/a", "/a/b c", "/a/b/c/d/e/f/g/h"] {
            assert!(dir(ok).is_ok(), "{ok}");
        }
        let long = format!("/{}", "x".repeat(65));
        for bad in [
            "maps",
            "/a//b",
            "/a/",
            "/a/b/c/d/e/f/g/h/i",
            "/..",
            "/a/./b",
            &long[..],
        ] {
            assert!(dir(bad).is_err(), "{bad}");
        }
        assert!(dir(&format!("/{}", "x".repeat(64))).is_ok());
    }

    #[test]
    fn reactions_are_emoji_and_nothing_else() {
        for ok in ["👍", "❤️", "👨‍👩‍👧", "🏳️‍🌈", "👍🏽", "🇩🇪", "1️⃣", "🏴󠁧󠁢󠁳󠁣󠁴󠁿"]
        {
            assert!(is_emoji(ok), "{ok}");
        }
        for bad in [
            "",
            "ok",
            "1",
            "👍 ",
            "<b>",
            "\u{200D}",
            "\u{FE0F}\u{200D}",
            "a👍",
        ] {
            assert!(!is_emoji(bad), "{bad:?}");
        }
        assert!(!is_emoji(&"👍".repeat(9)));

        // Everything the client's picker offers is accepted.
        let picker = include_str!("../../client/src/data/emoji.json");
        let groups: Vec<serde_json::Value> = serde_json::from_str(picker).unwrap();
        let mut seen = 0;
        for item in groups.iter().flat_map(|g| g["items"].as_array().unwrap()) {
            let emoji = item[0].as_str().unwrap();
            assert!(is_emoji(emoji), "{emoji} ({})", item[1]);
            seen += 1;
        }
        assert!(seen > 1500);
    }

    #[test]
    fn secrets_compare_by_value() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"abcd"));
    }
}
