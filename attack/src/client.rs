//! A client that keeps to the protocol where it has to (keys, signatures)
//! and to nothing else. Connections can come from any loopback address, so
//! that limits per address can be seen working, or not.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use ed25519_dalek::{Signer, SigningKey};
use futures_util::{SinkExt, StreamExt};
use schatter_proto as proto;
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

pub type Ws = tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>;

pub const TS: i64 = 1_700_000_000_000;

pub fn random_hex(n: usize) -> String {
    let mut b = vec![0u8; n];
    getrandom::fill(&mut b).unwrap();
    hex::encode(b)
}

/// An id as the server wants one: 16 to 40 letters and digits.
pub fn new_id() -> String {
    random_hex(12)
}

pub fn new_key() -> SigningKey {
    let mut b = [0u8; 32];
    getrandom::fill(&mut b).unwrap();
    SigningKey::from_bytes(&b)
}

/// The n-th loopback address an attacker uses (127.1.x.y); the honest
/// member always comes from 127.0.0.1.
pub fn attacker_ip(n: usize) -> IpAddr {
    IpAddr::V4(Ipv4Addr::new(127, 1, (n / 250) as u8, (n % 250 + 1) as u8))
}

pub async fn tcp_from(
    ip: IpAddr,
    addr: SocketAddr,
    rcvbuf: Option<u32>,
) -> Result<tokio::net::TcpStream> {
    let socket = tokio::net::TcpSocket::new_v4()?;
    if let Some(size) = rcvbuf {
        socket.set_recv_buffer_size(size)?;
    }
    socket.bind(SocketAddr::new(ip, 0))?;
    Ok(socket.connect(addr).await?)
}

pub async fn ws_from(ip: IpAddr, addr: SocketAddr, rcvbuf: Option<u32>) -> Result<Ws> {
    let tcp = tcp_from(ip, addr, rcvbuf).await?;
    let (ws, _) = tokio_tungstenite::client_async(format!("ws://{addr}/ws"), tcp).await?;
    Ok(ws)
}

#[derive(Clone)]
pub struct Identity {
    pub key: SigningKey,
    pub id: String,
    pub name: String,
    pub ip: IpAddr,
}

impl Identity {
    pub fn new(name: &str, ip: IpAddr) -> Identity {
        let key = new_key();
        let id = hex::encode(key.verifying_key().to_bytes());
        Identity {
            key,
            id,
            name: name.into(),
            ip,
        }
    }
}

pub struct Client {
    pub ws: Ws,
    pub me: Identity,
    pub server_id: String,
    pub ready: Value,
}

impl Client {
    /// Logs in; `Err` if the server says no (the text says why).
    pub async fn login(
        addr: SocketAddr,
        me: &Identity,
        invite: Option<&str>,
        claim: Option<&str>,
    ) -> Result<Client> {
        Self::login_with(addr, me, invite, claim, None).await
    }

    pub async fn login_with(
        addr: SocketAddr,
        me: &Identity,
        invite: Option<&str>,
        claim: Option<&str>,
        rcvbuf: Option<u32>,
    ) -> Result<Client> {
        let mut ws = ws_from(me.ip, addr, rcvbuf).await?;
        let nonce = random_hex(32);
        send(&mut ws, &json!({"t": "hello", "nonce": nonce})).await?;
        let challenge = recv(&mut ws, Duration::from_secs(10)).await?;
        if challenge["t"] != "challenge" {
            bail!("no challenge: {challenge}");
        }
        let server_id = challenge["server"]["id"]
            .as_str()
            .context("server id")?
            .to_owned();
        let server_nonce = challenge["nonce"].as_str().context("nonce")?;
        if !proto::verify(
            &server_id,
            &proto::server_proof_payload(&nonce, server_nonce),
            challenge["sig"].as_str().unwrap_or(""),
        ) {
            bail!("server proof does not hold");
        }
        let host = addr.to_string();
        let sig = hex::encode(
            me.key
                .sign(proto::auth_payload(&server_id, &host, server_nonce).as_bytes())
                .to_bytes(),
        );
        send(
            &mut ws,
            &json!({"t": "auth", "user": me.id, "sig": sig, "name": me.name, "host": host,
                    "invite": invite, "claim": claim}),
        )
        .await?;
        let ready = recv(&mut ws, Duration::from_secs(20)).await?;
        if ready["t"] != "ready" {
            bail!("refused: {ready}");
        }
        Ok(Client {
            ws,
            me: me.clone(),
            server_id,
            ready,
        })
    }

    pub fn sign(&self, payload: &str) -> String {
        hex::encode(self.me.key.sign(payload.as_bytes()).to_bytes())
    }

    pub async fn send(&mut self, v: &Value) -> Result<()> {
        send(&mut self.ws, v).await
    }

    pub async fn recv(&mut self, wait: Duration) -> Result<Value> {
        recv(&mut self.ws, wait).await
    }

    /// The next frame of type `t`, skipping others.
    pub async fn recv_t(&mut self, t: &str, wait: Duration) -> Result<Value> {
        let end = tokio::time::Instant::now() + wait;
        loop {
            let left = end.saturating_duration_since(tokio::time::Instant::now());
            let v = self.recv(left).await?;
            if v["t"] == t {
                return Ok(v);
            }
        }
    }

    /// Everything that arrives within `wait`.
    pub async fn drain(&mut self, wait: Duration) -> Vec<Value> {
        let end = tokio::time::Instant::now() + wait;
        let mut out = Vec::new();
        loop {
            let left = end.saturating_duration_since(tokio::time::Instant::now());
            if left.is_zero() {
                return out;
            }
            match self.recv(left).await {
                Ok(v) => out.push(v),
                Err(_) => return out,
            }
        }
    }

    pub fn channel(&self, kind: &str) -> String {
        channel_of(&self.ready, kind)
    }

    pub fn msg(&self, channel: &str, content: &str) -> (String, Value) {
        let id = new_id();
        let sig = self.sign(&proto::message_payload(
            &self.server_id,
            channel,
            &id,
            TS,
            content,
        ));
        let v = json!({"t": "send", "channel": channel, "id": id, "ts": TS, "content": content, "sig": sig});
        (id, v)
    }

    pub fn msg_meta(&self, channel: &str, meta: &str, content: &str) -> Value {
        let id = new_id();
        let sig = self.sign(&proto::message_payload_v2(
            &self.server_id,
            channel,
            &id,
            TS,
            meta,
            content,
        ));
        json!({"t": "send", "channel": channel, "id": id, "ts": TS, "content": content, "meta": meta, "sig": sig})
    }

    pub fn react(&self, channel: &str, id: &str, emoji: &str, on: bool) -> Value {
        let sig = self.sign(&proto::react_payload(
            &self.server_id,
            channel,
            id,
            TS,
            on,
            emoji,
        ));
        json!({"t": "react", "channel": channel, "id": id, "emoji": emoji, "on": on, "ts": TS, "sig": sig})
    }

    pub fn act(&self, act: &Value) -> Value {
        let id = new_id();
        let act = act.to_string();
        let sig = self.sign(&proto::act_payload(&self.server_id, &id, TS, &act));
        json!({"t": "act", "id": id, "ts": TS, "act": act, "sig": sig})
    }

    /// A press of `button` of the message `msg`, signed now: a press of
    /// another time is refused before the budget is reached.
    pub fn press(&self, channel: &str, msg: &str, button: &str) -> Value {
        let id = new_id();
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64);
        let sig = self.sign(&proto::press_payload(&self.server_id, channel, msg, button, &id, ts));
        json!({"t": "press", "channel": channel, "msg": msg, "button": button, "id": id,
               "ts": ts, "sig": sig})
    }

    pub fn poke(&self, to: &str) -> Value {
        let id = new_id();
        let sig = self.sign(&proto::poke_payload(&self.server_id, to, &id, TS, ""));
        json!({"t": "poke", "to": to, "id": id, "ts": TS, "text": "", "sig": sig})
    }

    pub async fn close(mut self) {
        let _ = tokio::time::timeout(Duration::from_secs(2), self.ws.close(None)).await;
    }
}

pub fn channel_of(ready: &Value, kind: &str) -> String {
    ready["channels"]
        .as_array()
        .and_then(|cs| cs.iter().find(|c| c["kind"] == kind))
        .and_then(|c| c["id"].as_str())
        .unwrap_or_default()
        .to_owned()
}

pub async fn send(ws: &mut Ws, v: &Value) -> Result<()> {
    ws.send(Message::Text(v.to_string().into())).await?;
    Ok(())
}

pub async fn recv(ws: &mut Ws, wait: Duration) -> Result<Value> {
    let end = tokio::time::Instant::now() + wait;
    loop {
        let msg = tokio::time::timeout_at(end, ws.next())
            .await
            .context("timed out")?
            .context("closed")??;
        match msg {
            Message::Text(t) => return Ok(serde_json::from_str(t.as_str())?),
            Message::Close(c) => bail!("closed by server: {c:?}"),
            _ => {}
        }
    }
}

/// The owner, an unlimited invite, and the ready frame.
pub struct World {
    pub addr: SocketAddr,
    pub owner: Client,
    pub invite: String,
    pub general: String,
    pub lounge: String,
}

impl World {
    pub async fn new(addr: SocketAddr, claim: &str) -> Result<World> {
        let me = Identity::new("Owner", IpAddr::V4(Ipv4Addr::LOCALHOST));
        let mut owner = Client::login(addr, &me, None, Some(claim)).await?;
        let a = owner.act(&json!({"k": "invite_create"}));
        owner.send(&a).await?;
        let inv = owner.recv_t("invite", Duration::from_secs(5)).await?;
        let invite = inv["code"].as_str().context("invite code")?.to_owned();
        let general = owner.channel("text");
        let lounge = owner.channel("voice");
        Ok(World {
            addr,
            owner,
            invite,
            general,
            lounge,
        })
    }

    /// A new member, joined through the invite from `ip`.
    pub async fn member(&self, name: &str, ip: IpAddr) -> Result<(Identity, Client)> {
        let me = Identity::new(name, ip);
        let c = Client::login(self.addr, &me, Some(&self.invite), None).await?;
        Ok((me, c))
    }
}

pub fn pct(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return f64::NAN;
    }
    let i = ((sorted.len() - 1) as f64 * p).round() as usize;
    sorted[i.min(sorted.len() - 1)]
}
