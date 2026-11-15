//! One WebSocket connection: handshake, then request dispatch.

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use axum::extract::ws::{Message as WsMessage, WebSocket};
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use tokio::sync::mpsc;

use crate::app::{App, Out, Outbox};
use crate::auth;
use crate::db::InsertMessage;
use crate::proto::*;
use crate::voice::SessionId;

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(20);
const PING_INTERVAL: Duration = Duration::from_secs(25);
const IDLE_TIMEOUT: Duration = Duration::from_secs(90);

type Sink = SplitSink<WebSocket, WsMessage>;
type Stream = SplitStream<WebSocket>;

/// A request that could not be fulfilled; reported to the client as `error`.
struct Reject {
    code: &'static str,
    message: String,
    r#ref: Option<String>,
}

impl Reject {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            r#ref: None,
        }
    }
    fn bad(message: impl Into<String>) -> Self {
        Self::new("bad_request", message)
    }
    fn forbidden() -> Self {
        Self::new("forbidden", "You are not allowed to do that.")
    }
    fn not_found(what: &str) -> Self {
        Self::new("not_found", format!("{what} not found."))
    }
    fn with_ref(mut self, r: &str) -> Self {
        self.r#ref = Some(r.to_owned());
        self
    }
    fn into_msg(self) -> ServerMsg {
        ServerMsg::Error {
            code: self.code,
            message: self.message,
            r#ref: self.r#ref,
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

pub async fn handle(app: Arc<App>, socket: WebSocket) {
    let (mut sink, mut stream) = socket.split();

    let user = match tokio::time::timeout(
        HANDSHAKE_TIMEOUT,
        handshake(&app, &mut sink, &mut stream),
    )
    .await
    {
        Ok(Ok(Some(user))) => user,
        _ => {
            let _ = sink.close().await;
            return;
        }
    };

    let (outbox, rx) = Outbox::new();
    let Some((session, came_online)) = app.register(&user.id, outbox.clone()) else {
        let reject = Reject::new(
            "rate_limited",
            "This identity is connected from too many places at once.",
        );
        let _ = send(&mut sink, &reject.into_msg()).await;
        let _ = sink.close().await;
        return;
    };
    let writer = tokio::spawn(write_loop(sink, rx, outbox.clone()));

    let conn = Conn {
        app: app.clone(),
        session,
        user: user.id.clone(),
        requests: TokenBucket::new(60.0, 30.0),
        messages: TokenBucket::new(8.0, 2.0),
        voice: TokenBucket::new(4.0, 0.5),
        profile: TokenBucket::new(3.0, 0.2),
    };
    tokio::select! {
        result = conn.run(user, came_online, &mut stream) => {
            if let Err(e) = result {
                tracing::error!("session {session}: {e:#}");
            }
        }
        // A client that stops reading is disconnected instead of being
        // allowed to make the server buffer without bound.
        _ = outbox.overflowed() => {
            tracing::warn!("session {session} dropped: it is not reading what it is sent");
        }
    }

    let went_offline = app.unregister(session);
    writer.abort();
    if went_offline && let Ok(Some(member)) = app.db.user(&conn.user) {
        app.broadcast(&ServerMsg::Member { member });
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

/// Next JSON frame from the client, `None` when the connection is over.
async fn next_msg(stream: &mut Stream) -> Option<Result<ClientMsg, serde_json::Error>> {
    loop {
        // Clients answer our pings, so silence this long means the peer is
        // gone and the connection is only holding resources.
        let frame = tokio::time::timeout(IDLE_TIMEOUT, stream.next())
            .await
            .ok()?;
        match frame? {
            Ok(WsMessage::Text(text)) => return Some(serde_json::from_str(text.as_str())),
            Ok(WsMessage::Close(_)) | Err(_) => return None,
            Ok(_) => continue, // ping/pong/binary
        }
    }
}

/// Mutual authentication. Returns the authenticated member, or `None` if the
/// client was turned away (it has been told why).
async fn handshake(app: &App, sink: &mut Sink, stream: &mut Stream) -> Result<Option<Member>> {
    let Some(Ok(ClientMsg::Hello {
        nonce: client_nonce,
    })) = next_msg(stream).await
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

    let Some(Ok(ClientMsg::Auth {
        user,
        sig,
        name,
        host,
        invite,
        claim,
    })) = next_msg(stream).await
    else {
        return Ok(None);
    };

    match admit(app, &server_nonce, &user, &sig, &name, &host, invite, claim) {
        Ok(member) => Ok(Some(member)),
        Err(reject) => {
            send(sink, &reject.into_msg()).await?;
            Ok(None)
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn admit(
    app: &App,
    server_nonce: &str,
    user: &str,
    sig: &str,
    name: &str,
    host: &str,
    invite: Option<String>,
    claim: Option<String>,
) -> Reply<Member> {
    if host.contains('\n') || host.len() > 255 {
        return Err(Reject::bad("Invalid host."));
    }
    // Binding the signature to our host stops another server from relaying
    // this login to us.
    if let Some(expected) = app.cfg.public_host()
        && !host.eq_ignore_ascii_case(expected)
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

    let existing = app.db.user(user)?;

    // The claim token turns whoever presents it first into the owner.
    let claims_ownership = match claim.as_deref() {
        Some(token) if !token.is_empty() => {
            let valid = app
                .db
                .meta("claim_token")?
                .is_some_and(|expected| constant_time_eq(expected.as_bytes(), token.as_bytes()));
            if !valid || app.db.has_owner()? {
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
            let name = clean_name(name, MAX_NAME_LEN)
                .ok_or_else(|| Reject::bad("Please choose a display name (1–32 characters)."))?;
            let admitted = claims_ownership
                || app.cfg.open
                || match invite.as_deref() {
                    Some(code) if !code.is_empty() => app.db.redeem_invite(code)?,
                    _ => false,
                };
            if !admitted {
                return Err(Reject::new(
                    "invite_required",
                    "You need a valid invite to join this server.",
                ));
            }
            app.db.insert_user(user, &name, Role::Member)?;
            Member {
                id: user.to_owned(),
                name,
                role: Role::Member,
                online: false,
            }
        }
    };

    if claims_ownership {
        app.db.set_user_role(user, Role::Owner)?;
        app.db.delete_meta("claim_token")?;
        member.role = Role::Owner;
        tracing::info!("{} ({}) claimed ownership", member.name, &member.id[..8]);
    }
    Ok(member)
}

struct Conn {
    app: Arc<App>,
    session: SessionId,
    user: String,
    /// Everything a client sends. When exhausted, reading simply pauses, so
    /// a flood backs up into the sender's own network buffers.
    requests: TokenBucket,
    /// Stricter budgets for things that are stored or fan out to everyone.
    messages: TokenBucket,
    voice: TokenBucket,
    profile: TokenBucket,
}

impl Conn {
    async fn run(&self, mut me: Member, came_online: bool, stream: &mut Stream) -> Result<()> {
        let app = &self.app;
        me.online = true;
        app.send_to(
            self.session,
            &ServerMsg::Ready {
                me: me.clone(),
                server: app.server_info(),
                channels: app.db.channels()?,
                members: app.members()?,
                voice: app.voice_states(),
            },
        );
        if came_online {
            app.broadcast(&ServerMsg::Member { member: me });
        }

        while let Some(msg) = next_msg(stream).await {
            self.requests.acquire().await;
            let result = match msg {
                Ok(msg) => self.dispatch(msg),
                Err(e) => Err(Reject::bad(format!("Malformed message: {e}"))),
            };
            if let Err(reject) = result {
                app.send_to(self.session, &reject.into_msg());
            }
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

    fn me(&self) -> Reply<Member> {
        self.app
            .db
            .user(&self.user)?
            .ok_or_else(|| Reject::new("forbidden", "You are no longer a member."))
    }

    fn require(&self, role: Role) -> Reply<Member> {
        let me = self.me()?;
        if me.role < role {
            return Err(Reject::forbidden());
        }
        Ok(me)
    }

    fn channel(&self, id: &str, kind: ChannelKind) -> Reply<Channel> {
        match self.app.db.channel(id)? {
            Some(c) if c.kind == kind => Ok(c),
            _ => Err(Reject::not_found("Channel")),
        }
    }

    fn dispatch(&self, msg: ClientMsg) -> Reply {
        let app = &self.app;
        match msg {
            ClientMsg::Hello { .. } | ClientMsg::Auth { .. } => {
                Err(Reject::bad("Already authenticated."))
            }

            ClientMsg::Send {
                channel,
                id,
                ts,
                content,
                sig,
            } => self
                .send_message(&channel, &id, ts, &content, &sig)
                .map_err(|r| r.with_ref(&id)),

            ClientMsg::History {
                channel,
                before,
                limit,
            } => {
                self.channel(&channel, ChannelKind::Text)?;
                let limit = limit.unwrap_or(HISTORY_PAGE).clamp(1, 100);
                let (messages, more) = app.db.history(&channel, before, limit)?;
                app.send_to(
                    self.session,
                    &ServerMsg::History {
                        channel,
                        messages,
                        more,
                    },
                );
                Ok(())
            }

            ClientMsg::SetName { name } => {
                self.limit(&self.profile)?;
                let name = clean_name(&name, MAX_NAME_LEN)
                    .ok_or_else(|| Reject::bad("Names must be 1–32 characters."))?;
                app.db.set_user_name(&self.user, &name)?;
                self.broadcast_member(&self.user)
            }

            ClientMsg::ChannelCreate { name, kind } => {
                self.require(Role::Admin)?;
                let name = clean_name(&name, MAX_CHANNEL_NAME_LEN)
                    .ok_or_else(|| Reject::bad("Channel names must be 1–48 characters."))?;
                let channel = app
                    .db
                    .insert_channel(&auth::random_hex::<12>(), &name, kind)?;
                app.broadcast(&ServerMsg::Channel { channel });
                Ok(())
            }

            ClientMsg::ChannelDelete { id } => {
                self.require(Role::Admin)?;
                app.voice_close_channel(&id);
                if !app.db.delete_channel(&id)? {
                    return Err(Reject::not_found("Channel"));
                }
                app.broadcast(&ServerMsg::ChannelDeleted { id });
                Ok(())
            }

            ClientMsg::ServerRename { name } => {
                self.require(Role::Owner)?;
                let name = clean_name(&name, MAX_CHANNEL_NAME_LEN)
                    .ok_or_else(|| Reject::bad("Server names must be 1–48 characters."))?;
                app.rename(&name)?;
                Ok(())
            }

            ClientMsg::InviteCreate {
                max_uses,
                expires_in,
            } => {
                let me = self.require(Role::Admin)?;
                let code = auth::random_code();
                let expires_at = expires_in
                    .filter(|s| *s > 0)
                    .map(|s| crate::db::now_ms().saturating_add(s.saturating_mul(1000)));
                app.db
                    .insert_invite(&code, &me.id, max_uses.filter(|n| *n > 0), expires_at)?;
                app.send_to(self.session, &ServerMsg::Invite { code });
                Ok(())
            }

            ClientMsg::SetRole { user, role } => {
                self.require(Role::Owner)?;
                if user == self.user || role == Role::Owner {
                    return Err(Reject::bad("Ownership cannot be changed this way."));
                }
                if app.db.user(&user)?.is_none() {
                    return Err(Reject::not_found("Member"));
                }
                app.db.set_user_role(&user, role)?;
                self.broadcast_member(&user)
            }

            ClientMsg::VoiceJoin { channel, sdp } => {
                self.limit(&self.voice)?;
                self.me()?;
                self.channel(&channel, ChannelKind::Voice)?;
                if sdp.len() > 32 * 1024 {
                    return Err(Reject::bad("Offer too large."));
                }
                app.voice_join(self.session, &self.user, &channel, sdp);
                Ok(())
            }

            ClientMsg::VoiceSdp { sdp } => {
                if sdp.len() > 64 * 1024 {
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
                app.voice_set_state(self.session, muted, deafened);
                Ok(())
            }

            ClientMsg::ScreenStart { audio } => {
                self.limit(&self.voice)?;
                if !app.screen_share(self.session, true, audio) {
                    return Err(Reject::bad("Join a voice channel first."));
                }
                Ok(())
            }

            ClientMsg::ScreenStop => {
                app.screen_share(self.session, false, false);
                Ok(())
            }

            ClientMsg::ScreenWatch { user, watch } => {
                // Unwatching someone who already left is not an error.
                if !app.screen_watch(self.session, &user, watch) && watch {
                    return Err(Reject::not_found("Screen"));
                }
                Ok(())
            }
        }
    }

    fn send_message(&self, channel: &str, id: &str, ts: i64, content: &str, sig: &str) -> Reply {
        let app = &self.app;
        if !self.messages.take() {
            return Err(Reject::new(
                "rate_limited",
                "You are sending messages too quickly.",
            ));
        }
        self.me()?;
        if !(16..=40).contains(&id.len()) || !id.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err(Reject::bad("Invalid message id."));
        }
        if content.trim().is_empty() {
            return Err(Reject::bad("Message is empty."));
        }
        if content.chars().count() > MAX_CONTENT_LEN || content.contains('\0') {
            return Err(Reject::bad("Message is too long."));
        }
        self.channel(channel, ChannelKind::Text)?;

        // The author signs what they said, so neither this server nor anyone
        // relaying the message later can alter or forge it.
        let payload = auth::message_payload(app.key.id(), channel, id, ts, content);
        if !auth::verify(&self.user, &payload, sig) {
            return Err(Reject::new("bad_signature", "Signature check failed."));
        }

        match app
            .db
            .insert_message(id, channel, &self.user, content, ts, sig)?
        {
            InsertMessage::Inserted(m) => {
                app.broadcast(&ServerMsg::Message { m });
                Ok(())
            }
            InsertMessage::DuplicateId => Err(Reject::bad("Duplicate message id.")),
        }
    }

    fn broadcast_member(&self, user: &str) -> Reply {
        if let Some(mut member) = self.app.db.user(user)? {
            member.online = self.app.is_online(user);
            self.app.broadcast(&ServerMsg::Member { member });
        }
        Ok(())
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

/// Characters that change how text is displayed without being visible:
/// direction overrides and zero-width characters. They let one name be
/// rendered as another, so they are not allowed in names.
fn is_invisible(c: char) -> bool {
    matches!(c,
        '\u{00AD}' | '\u{061C}' | '\u{180E}' | '\u{200B}'..='\u{200F}'
        | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}')
}

/// Compares secrets without revealing through timing where they differ.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Simple per-connection rate limiter.
struct TokenBucket {
    capacity: f64,
    per_second: f64,
    state: std::sync::Mutex<(f64, Instant)>,
}

impl TokenBucket {
    fn new(capacity: f64, per_second: f64) -> Self {
        Self {
            capacity,
            per_second,
            state: std::sync::Mutex::new((capacity, Instant::now())),
        }
    }

    fn take(&self) -> bool {
        self.try_take().is_ok()
    }

    /// Takes a token, or says how long until one is available.
    fn try_take(&self) -> Result<(), Duration> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        let refill = now.duration_since(state.1).as_secs_f64() * self.per_second;
        state.0 = (state.0 + refill).min(self.capacity);
        state.1 = now;
        if state.0 >= 1.0 {
            state.0 -= 1.0;
            Ok(())
        } else if self.per_second > 0.0 {
            Err(Duration::from_secs_f64((1.0 - state.0) / self.per_second))
        } else {
            Err(Duration::MAX)
        }
    }

    /// Waits until a token is available.
    async fn acquire(&self) {
        while let Err(wait) = self.try_take() {
            tokio::time::sleep(wait).await;
        }
    }
}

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
    fn bucket_allows_bursts_then_limits() {
        let bucket = TokenBucket::new(3.0, 0.0);
        assert!(bucket.take());
        assert!(bucket.take());
        assert!(bucket.take());
        assert!(!bucket.take());
    }

    #[test]
    fn secrets_compare_by_value() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"abcd"));
    }
}
