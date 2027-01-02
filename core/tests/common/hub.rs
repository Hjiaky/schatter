//! A server with encrypted channels and nothing else, in memory: the groups
//! are `schatter_mls::testing`'s, and around them is what the core needs of
//! the protocol, over real connections. It can hold back, cut off and lie.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use schatter_core::wire::{Access, Encrypted, Frame, Message, Request, What};
use schatter_core::{Devices, Event, Identity, Options, Seal, Session, State};
use schatter_mls::testing::{Refusal, Server};
use schatter_mls::wire::{Act, Frame as Mls};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message as Ws;

pub fn now() -> i64 {
    let since = std::time::UNIX_EPOCH.elapsed().unwrap();
    since.as_millis() as i64
}

/// All that is in a folder, in place of what was in the other.
pub fn copy(from: &Path, to: &Path) {
    let _ = std::fs::remove_dir_all(to);
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let to = to.join(entry.file_name());
        match entry.file_type().unwrap().is_dir() {
            true => copy(&entry.path(), &to),
            false => drop(std::fs::copy(entry.path(), to).unwrap()),
        }
    }
}

struct Line {
    user: String,
    out: mpsc::UnboundedSender<Option<Value>>,
    /// What it is not given for now.
    held: Option<Vec<Value>>,
    hello: bool,
}

pub struct Hub {
    pub mls: Server,
    lines: BTreeMap<usize, Line>,
    names: BTreeMap<String, String>,
    pub messages: Vec<Value>,
    seq: i64,
    read: BTreeMap<(String, String), i64>,
    mods: BTreeSet<String>,
    /// Every frame that came in.
    pub heard: Vec<Value>,
    /// The next commit's connection is cut: before it is taken or after.
    pub cut: Option<bool>,
    /// Whether it lists the feature.
    pub serves: bool,
    /// Every frame of the groups' that went out, if that is wanted.
    pub record: Option<Vec<Value>>,
    /// Who was put out of which channel, to be said at every `mls_hello`.
    ended: Vec<(String, Value)>,
    /// Says nothing to `mls_hello`.
    pub mute: bool,
    /// Every page of history is the newest one, and there is always more.
    pub circles: bool,
    /// Frames of this kind are never sent, as if the line were slow.
    pub unsaid: Option<&'static str>,
}

#[derive(Clone)]
pub struct Shared {
    pub hub: Arc<Mutex<Hub>>,
    pub key: Identity,
    pub url: String,
    /// What lets somebody in, where the server is a real one.
    pub invite: Option<String>,
    pub claim: Option<String>,
}

impl Shared {
    /// The way to a server that runs elsewhere. Of the hub there is nothing.
    pub async fn to(url: &str) -> Self {
        let mut shared = Self::start().await;
        shared.url = url.to_owned();
        shared
    }

    pub async fn start() -> Self {
        let key = Identity::generate("server").unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let hub = Arc::new(Mutex::new(Hub {
            mls: Server::new(key.id(), now()),
            lines: BTreeMap::new(),
            names: BTreeMap::new(),
            messages: Vec::new(),
            seq: 0,
            read: BTreeMap::new(),
            mods: BTreeSet::new(),
            heard: Vec::new(),
            cut: None,
            serves: true,
            record: None,
            ended: Vec::new(),
            mute: false,
            circles: false,
            unsaid: None,
        }));
        let shared = Self {
            hub,
            key,
            url,
            invite: None,
            claim: None,
        };
        let me = shared.clone();
        tokio::spawn(async move {
            for n in 0.. {
                let Ok((stream, _)) = listener.accept().await else {
                    return;
                };
                let me = me.clone();
                tokio::spawn(async move {
                    if let Ok(ws) = tokio_tungstenite::accept_async(stream).await {
                        me.serve(n, ws).await;
                    }
                });
            }
        });
        let ticking = shared.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_millis(200)).await;
                let mut hub = ticking.lock();
                hub.mls.tick(now());
                hub.flush();
            }
        });
        shared
    }

    pub fn lock(&self) -> MutexGuard<'_, Hub> {
        self.hub.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn options(&self, devices: &Devices) -> Options {
        let mut options = Options::new(&self.url);
        options.devices = Some(devices.clone());
        options.invite.clone_from(&self.invite);
        options.claim.clone_from(&self.claim);
        options
    }

    async fn serve(&self, n: usize, ws: tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>) {
        let (mut sink, mut from) = ws.split();
        let (out, mut queue) = mpsc::unbounded_channel::<Option<Value>>();
        tokio::spawn(async move {
            while let Some(Some(frame)) = queue.recv().await {
                if sink.send(Ws::Text(frame.to_string().into())).await.is_err() {
                    return;
                }
            }
            let _ = sink.close().await;
        });
        let nonce = "ab".repeat(32);
        while let Some(Ok(message)) = from.next().await {
            let Ws::Text(text) = message else { continue };
            let frame: Value = serde_json::from_str(text.as_str()).unwrap();
            match frame["t"].as_str().unwrap() {
                "hello" => {
                    let theirs = frame["nonce"].as_str().unwrap();
                    let proof = schatter_proto::server_proof_payload(theirs, &nonce);
                    let server = self.lock().info(self.key.id());
                    let sig = self.key.sign(&proof);
                    let _ = out.send(Some(json!({
                        "t": "challenge", "v": 1, "server": server, "nonce": nonce, "sig": sig,
                    })));
                }
                "auth" => {
                    let user = frame["user"].as_str().unwrap().to_owned();
                    let mut hub = self.lock();
                    let ready = hub.ready(self.key.id(), &user);
                    let _ = out.send(Some(ready));
                    hub.mls.connect(n, &user);
                    let line = Line {
                        user,
                        out: out.clone(),
                        held: None,
                        hello: false,
                    };
                    hub.lines.insert(n, line);
                }
                _ => {
                    let mut hub = self.lock();
                    if !hub.lines.contains_key(&n) {
                        break;
                    }
                    hub.heard.push(frame.clone());
                    hub.take(n, &frame);
                    hub.flush();
                }
            }
        }
        let mut hub = self.lock();
        hub.mls.disconnect(n);
        hub.lines.remove(&n);
    }
}

fn text(frame: &Value, key: &str) -> String {
    frame[key].as_str().unwrap_or_default().to_owned()
}

impl Hub {
    fn info(&self, id: &str) -> Value {
        let features = match self.serves {
            true => json!(["act", "msg2", "mls", "read"]),
            false => json!(["act", "msg2", "read"]),
        };
        json!({"id": id, "name": "Hub", "open": true, "version": "0", "features": features})
    }

    fn ready(&self, server: &str, user: &str) -> Value {
        let member = |id: &str| {
            let role = if self.mods.contains(id) {
                "mod"
            } else {
                "regular"
            };
            json!({"id": id, "name": "x", "role": role, "online": true})
        };
        let all: BTreeSet<&String> = self.lines.values().map(|l| &l.user).collect();
        let members: Vec<Value> = all
            .into_iter()
            .chain(&self.mods)
            .map(|u| member(u))
            .collect();
        json!({"t": "ready", "me": member(user), "server": self.info(server),
            "channels": [{"id": "general", "name": "general", "kind": "text"}],
            "members": members, "voice": []})
    }

    pub fn bare_ready(&self, user: &str) -> Value {
        self.ready(&self.mls.id, user)
    }

    /// The same again, with the encrypted channels that are to be read.
    pub fn ready_again(&mut self, n: usize) {
        let user = self.lines[&n].user.clone();
        let mut ready = self.ready(&self.mls.id, &user);
        let rooms = self.mls.rooms.iter();
        let rooms = rooms.filter(|(_, r)| r.list.contains(&user));
        for (id, _) in rooms {
            let row = self.row(id, &user)["channel"].clone();
            ready["channels"].as_array_mut().unwrap().push(row);
        }
        self.send(n, ready);
    }

    pub fn make_mod(&mut self, user: &str) {
        self.mods.insert(user.to_owned());
    }

    /// The connections of somebody.
    pub fn lines_of(&self, user: &str) -> Vec<usize> {
        let of = self.lines.iter().filter(|(_, l)| l.user == user);
        of.map(|(n, _)| *n).collect()
    }

    pub fn send(&mut self, n: usize, frame: Value) {
        if self.unsaid.is_some_and(|kind| frame["t"] == kind) {
            return;
        }
        if let Some(line) = self.lines.get_mut(&n) {
            match &mut line.held {
                Some(held) => held.push(frame),
                None => drop(line.out.send(Some(frame))),
            }
        }
    }

    pub fn send_to(&mut self, user: &str, frame: &Value) {
        for n in self.lines_of(user) {
            self.send(n, frame.clone());
        }
    }

    /// From now on `user` is told nothing, until `release`.
    pub fn hold(&mut self, user: &str) {
        for n in self.lines_of(user) {
            self.lines.get_mut(&n).unwrap().held = Some(Vec::new());
        }
    }

    /// Something for `user` ahead of all that is held back.
    pub fn push(&mut self, user: &str, frame: &Value) {
        for n in self.lines_of(user) {
            let _ = self.lines[&n].out.send(Some(frame.clone()));
        }
    }

    pub fn release(&mut self, user: &str) {
        for n in self.lines_of(user) {
            let held = self.lines.get_mut(&n).unwrap().held.take();
            for frame in held.into_iter().flatten() {
                self.send(n, frame);
            }
        }
    }

    pub fn cut_off(&mut self, n: usize) {
        self.mls.disconnect(n);
        if let Some(line) = self.lines.remove(&n) {
            let _ = line.out.send(None);
        }
    }

    pub fn cut_all(&mut self) {
        for n in self.lines.keys().copied().collect::<Vec<_>>() {
            self.cut_off(n);
        }
    }

    fn row(&self, channel: &str, user: &str) -> Value {
        let of = self.messages.iter().filter(|m| m["channel"] == channel);
        let last = of.filter_map(|m| m["seq"].as_i64()).max().unwrap_or(0);
        let read = self.read.get(&(user.to_owned(), channel.to_owned()));
        json!({"t": "channel", "channel": {"id": channel, "name": self.names.get(channel),
            "kind": "text", "last_seq": last, "read_seq": read,
            "can": ["view", "send", "react"]}})
    }

    /// Hands out what the groups have for anybody.
    pub fn flush(&mut self) {
        for n in self.lines.keys().copied().collect::<Vec<_>>() {
            while let Some(frame) = self.mls.next(n) {
                if matches!(frame, Mls::MlsState(_)) {
                    self.ready_again(n);
                }
                let mut frame = serde_json::to_value(frame).unwrap();
                if frame["t"] == "mls_ready" {
                    for device in frame["devices"].as_array_mut().unwrap() {
                        device["seen"] = json!(1234);
                    }
                }
                if let Some(record) = &mut self.record {
                    record.push(frame.clone());
                }
                self.send(n, frame);
            }
        }
    }

    fn refuse(&mut self, n: usize, reference: &str, code: &str) {
        let frame = json!({"t": "error", "code": code, "message": "no", "ref": reference});
        self.send(n, frame);
    }

    fn on_list(&self, channel: &str) -> Vec<String> {
        let room = self.mls.rooms.get(channel);
        room.map(|r| r.list.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub fn tell(&mut self, channel: &str, frame: &Value) {
        for user in self.on_list(channel) {
            for n in self.lines_of(&user) {
                if self.lines[&n].hello {
                    self.send(n, frame.clone());
                }
            }
        }
    }

    /// Everyone off the list hears so, with the action behind it.
    fn gone(&mut self, channel: &str, before: &[String], act: &Value) {
        let now = self.on_list(channel);
        for user in before.iter().filter(|u| !now.contains(u)) {
            let frame = json!({"t": "mls_gone", "channel": channel, "act": act});
            self.ended.push((user.clone(), frame.clone()));
            for n in self.lines_of(user) {
                self.send(n, frame.clone());
                self.ready_again(n);
            }
        }
    }

    fn take(&mut self, n: usize, frame: &Value) {
        let user = self.lines[&n].user.clone();
        let (t, channel, id) = (text(frame, "t"), text(frame, "channel"), text(frame, "id"));
        if t.starts_with("mls_") {
            return self.take_mls(n, &user, &t, &channel, frame);
        }
        match t.as_str() {
            "act" => {
                let act: Value = serde_json::from_str(&text(frame, "act")).unwrap();
                let mut signed = frame.clone();
                signed["user"] = json!(user);
                for key in ["t", "state"] {
                    signed.as_object_mut().unwrap().remove(key);
                }
                match act["k"].as_str().unwrap() {
                    "channel_create" => {
                        assert_eq!(act["enc"], 2);
                        let channel = text(&act, "id");
                        let state = serde_json::from_value(frame["state"].clone()).unwrap();
                        self.names.insert(channel.clone(), text(&act, "name"));
                        assert_eq!(act["state"], schatter_mls::Founding::hash(&state).unwrap(),);
                        if let Err(why) = self.mls.create(n, &channel, &state) {
                            panic!("{why:?}");
                        }
                    }
                    "acl_set" => {
                        let channel = text(&act, "channel");
                        let before = self.on_list(&channel);
                        let list = act["subjects"].as_array().unwrap();
                        let list: Vec<&str> =
                            list.iter().map(|s| &s.as_str().unwrap()[2..]).collect();
                        let behind: Act = serde_json::from_value(signed.clone()).unwrap();
                        for user in before.iter().filter(|u| !list.contains(&u.as_str())) {
                            self.mls.remove(&channel, user, Some(behind.clone()));
                        }
                        self.gone(&channel, &before, &signed);
                    }
                    "channel_delete" => {
                        let channel = text(&act, "id");
                        let before = self.on_list(&channel);
                        self.mls.rooms.remove(&channel);
                        self.gone(&channel, &before, &signed);
                    }
                    other => panic!("{other}"),
                }
                self.send(n, json!({"t": "acted", "id": id}));
            }
            "send" | "edit" | "eph" => {
                let meta = text(frame, "meta");
                match self.mls.say(n, &channel, &meta) {
                    Ok(()) => {}
                    Err(Refusal::Stale) => {
                        self.flush();
                        return self.refuse(n, &id, "mls_stale");
                    }
                    Err(_) => return self.refuse(n, &id, "forbidden"),
                }
                match t.as_str() {
                    "send" => {
                        self.seq += 1;
                        let m = json!({"seq": self.seq, "id": id, "channel": channel,
                            "author": user, "content": frame["content"], "meta": meta,
                            "ts": frame["ts"], "at": now(), "sig": frame["sig"]});
                        self.messages.push(m.clone());
                        self.tell(&channel, &json!({"t": "message", "m": m}));
                    }
                    "edit" => {
                        let m = self.messages.iter_mut().find(|m| m["id"] == *id).unwrap();
                        assert_eq!(m["author"], user);
                        m["content"] = frame["content"].clone();
                        m["meta"] = frame["meta"].clone();
                        m["edit"] = json!({"ts": frame["ts"], "sig": frame["sig"]});
                        let edited = json!({"t": "edited", "channel": channel, "id": id,
                            "content": m["content"], "meta": m["meta"], "edit": m["edit"]});
                        self.tell(&channel, &edited);
                    }
                    _ => {
                        let mut e = frame.clone();
                        e.as_object_mut().unwrap().remove("t");
                        e["author"] = json!(user);
                        e["at"] = json!(now());
                        for other in self.on_list(&channel) {
                            for line in self.lines_of(&other) {
                                if line != n {
                                    self.send(line, json!({"t": "eph", "e": e}));
                                }
                            }
                        }
                        self.send(
                            n,
                            json!({"t": "eph_sent", "id": id, "to": 1, "relay": false}),
                        );
                    }
                }
            }
            "history" => {
                let before = frame["before"].as_i64().filter(|_| !self.circles);
                let before = before.unwrap_or(i64::MAX);
                let limit = frame["limit"].as_u64().unwrap_or(50).min(50) as usize;
                let of = self.messages.iter().filter(|m| m["channel"] == *channel);
                let older: Vec<Value> = of
                    .filter(|m| m["seq"].as_i64().unwrap() < before)
                    .cloned()
                    .collect();
                let from = older.len().saturating_sub(limit);
                let page = json!({"t": "history", "channel": channel,
                    "messages": older[from..], "more": self.circles || from > 0});
                self.send(n, page);
            }
            "react" => {
                let mut frame = frame.clone();
                frame["t"] = json!("reaction");
                frame["user"] = json!(user);
                self.tell(&channel, &frame);
            }
            "delete" => {
                self.messages.retain(|m| m["id"] != *id);
                let mut frame = frame.clone();
                frame["t"] = json!("deleted");
                frame["by"] = json!(user);
                self.tell(&channel, &frame);
            }
            "read" => {
                let seq = frame["seq"].as_i64().unwrap();
                self.read.insert((user.clone(), channel.clone()), seq);
                self.send_to(&user, &json!({"t": "read", "channel": channel, "seq": seq}));
            }
            "acl_get" => {
                let list: Vec<String> = self.on_list(&channel);
                let list: Vec<String> = list.iter().map(|u| format!("u:{u}")).collect();
                let acl = json!({"t": "acl", "channel": channel, "lists": {"view": list}});
                self.send(n, acl);
            }
            other => panic!("{other}"),
        }
    }

    fn take_mls(&mut self, n: usize, user: &str, t: &str, channel: &str, frame: &Value) {
        if t == "mls_hello" {
            if self.mute {
                return;
            }
            self.lines.get_mut(&n).unwrap().hello = true;
            let here = |id: &str| {
                let room = self.mls.rooms.get(id);
                room.is_some_and(|r| r.list.contains(user))
            };
            let ended = self.ended.iter().filter(|(u, _)| u == user);
            let ended = ended.filter(|(_, f)| !here(f["channel"].as_str().unwrap()));
            let ended: Vec<Value> = ended.map(|(_, f)| f.clone()).collect();
            self.ready_again(n);
            for frame in ended {
                self.send(n, frame);
            }
        }
        let commits = matches!(t, "mls_commit" | "mls_restart");
        let cut = match commits {
            true => self.cut.take(),
            false => None,
        };
        if cut == Some(false) {
            return self.cut_off(n);
        }
        let before = self.on_list(channel);
        let request = serde_json::from_value(frame.clone()).unwrap();
        let done = self.mls.take(n, request);
        if cut == Some(true) {
            return self.cut_off(n);
        }
        match done {
            Ok(()) => {
                let mut act = frame["act"].clone();
                if !act.is_null() {
                    act["user"] = json!(user);
                }
                self.gone(channel, &before, &act);
            }
            Err(Refusal::Stale) => {}
            Err(_) if commits => self.refuse(n, channel, "forbidden"),
            Err(_) => self.refuse(n, t, "forbidden"),
        }
    }
}

// ---------------------------------------------------------------- people

pub struct Person {
    pub me: Identity,
    pub dir: PathBuf,
    pub devices: Devices,
    pub session: Option<Session>,
    pub state: State,
    /// Every frame that was passed on.
    pub frames: Vec<Frame>,
}

impl Drop for Person {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Person {
    pub async fn new(server: &Shared, name: &str) -> Self {
        Self::with(server, Identity::generate(name).unwrap(), "native").await
    }

    pub async fn with(server: &Shared, me: Identity, kind: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "schatter-channels-{}",
            schatter_core::new_id().unwrap()
        ));
        let devices = Devices::new(kind, &dir, Some([7; 32]));
        let options = server.options(&devices);
        let (session, ready) = Session::connect(&me, &options).await.unwrap();
        Self {
            me,
            dir,
            devices,
            session: Some(session),
            state: State::new(ready),
            frames: Vec::new(),
        }
    }

    pub fn id(&self) -> String {
        self.me.id().to_owned()
    }

    pub fn session(&self) -> &Session {
        self.session.as_ref().unwrap()
    }

    /// The program ends, and lets go of its folder.
    pub async fn stop(&mut self) {
        drop(self.session.take());
        // The folder is free once the task of the session is over.
        drop(std::mem::replace(
            &mut self.devices,
            Devices::new("native", "", None),
        ));
        tokio::time::sleep(Duration::from_millis(300)).await;
    }

    /// The connection ends, and another one begins. `crash`: the program did
    /// as well, and knows what is on its disk and nothing else.
    pub async fn again(&mut self, server: &Shared, crash: bool) {
        drop(self.session.take());
        if crash {
            self.stop().await;
            self.devices = Devices::new("native", &self.dir, Some([7; 32]));
        }
        let options = server.options(&self.devices);
        let (session, ready) = Session::connect(&self.me, &options).await.unwrap();
        self.session = Some(session);
        if crash {
            self.state = State::new(ready);
        } else {
            self.state.apply(&Frame::Ready(Box::new(ready)));
        }
    }

    pub async fn next(&mut self) -> bool {
        match self.session.as_mut().unwrap().next().await {
            Some(Event::Frame(frame)) => {
                self.state.apply(&frame);
                self.frames.push(frame);
                true
            }
            Some(Event::Closed(_)) | None => false,
            Some(other) => panic!("{other:?}"),
        }
    }

    /// Takes what comes until `is` says yes.
    pub async fn until(&mut self, what: &str, is: impl Fn(&Person) -> bool) {
        let done = tokio::time::timeout(Duration::from_secs(20), async {
            while !is(self) {
                assert!(self.next().await, "closed while waiting: {what}");
            }
        });
        if done.await.is_err() {
            let last = self.frames.iter().rev().take(6).collect::<Vec<_>>();
            panic!("waited for: {what}\n{last:#?}\n{:#?}", self.state.devices);
        }
    }

    pub async fn closed(&mut self) {
        let over = async { while self.next().await {} };
        tokio::time::timeout(Duration::from_secs(5), over)
            .await
            .expect("not closed");
    }

    pub fn of<'a>(&'a self, channel: &str) -> &'a Encrypted {
        self.state.encrypted(channel).expect("no such channel")
    }

    pub async fn access(&mut self, channel: &str, access: Access) {
        let what = format!("{access:?}");
        self.until(&what, |p| {
            p.state
                .encrypted(channel)
                .is_some_and(|c| c.access == access)
        })
        .await;
    }

    pub async fn open(&mut self, channel: &str) {
        self.access(channel, Access::Open).await;
    }

    pub fn message(&self, channel: &str, id: &str) -> Option<&Message> {
        let log = self.state.log(channel)?;
        log.messages.iter().find(|m| m.id == id)
    }

    /// Waits until a message reads like this here.
    pub async fn reads(&mut self, channel: &str, id: &str, text: &str) {
        self.until(&format!("{id} as {text}"), |p| {
            p.message(channel, id)
                .is_some_and(|m| m.seal == Seal::Open && m.verified && m.content == text)
        })
        .await;
    }

    pub async fn acted(&mut self, act: &str) {
        self.until("acted", |p| {
            p.frames.iter().any(|f| match f {
                Frame::Acted { id } => id == act,
                Frame::Error { reference, .. } if reference.as_deref() == Some(act) => {
                    panic!("refused: {f:?}")
                }
                _ => false,
            })
        })
        .await;
    }

    /// The code an error for this id has.
    pub async fn refused(&mut self, of: &str) -> String {
        let code = |f: &Frame| match f {
            Frame::Error {
                reference, code, ..
            } if reference.as_deref() == Some(of) => Some(code.clone()),
            _ => None,
        };
        self.until("a refusal", |p| p.frames.iter().any(|f| code(f).is_some()))
            .await;
        self.frames.iter().find_map(code).unwrap()
    }

    pub fn lines(&self, channel: &str) -> Vec<What> {
        let lines = self.state.lines(channel).into_iter();
        lines.map(|l| l.what).collect()
    }

    pub async fn people(&mut self, channel: &str, devices: usize) {
        self.until(&format!("{devices} devices"), |p| {
            p.state.encrypted(channel).is_some_and(|c| {
                c.access == Access::Open
                    && c.readers.iter().map(|r| r.devices.len()).sum::<usize>() == devices
            })
        })
        .await;
    }

    pub async fn make(&mut self) -> String {
        let (act, channel) = self.session().create_encrypted("plans").await.unwrap();
        self.acted(&act).await;
        self.open(&channel).await;
        channel
    }

    pub async fn let_in(&mut self, channel: &str, users: &[String]) {
        let act = self.session().let_in(channel, users).await.unwrap();
        self.acted(&act).await;
    }

    pub async fn page(&mut self, channel: &str) {
        let n = self.frames.len();
        let request = Request::History {
            channel: channel.into(),
            before: None,
            after: None,
            around: None,
            limit: None,
        };
        self.session().request(request).await.unwrap();
        self.until("a page", |p| {
            let new = p.frames.iter().skip(n);
            new.into_iter()
                .any(|f| matches!(f, Frame::History { channel: c, .. } if c == channel))
        })
        .await;
    }
}

/// Olivia has a channel, and Mo is in it.
pub async fn two(server: &Shared) -> (Person, Person, String) {
    let mut olivia = Person::new(server, "Olivia").await;
    let mut mo = Person::new(server, "Mo").await;
    let ready = |p: &Person| !p.state.devices.is_empty();
    mo.until("his device", ready).await;
    let channel = olivia.make().await;
    olivia.let_in(&channel, &[mo.id()]).await;
    mo.people(&channel, 2).await;
    olivia.people(&channel, 2).await;
    (olivia, mo, channel)
}
