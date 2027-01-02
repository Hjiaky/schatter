//! Encrypted channels (feature `mls`): the machine a client runs, over real
//! connections, and clients that do what no machine would.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use schatter_mls::machine::{Came, Kind, NotSealed, Opened, Sealed, Shut, Why};
use schatter_mls::message::What;
use schatter_mls::wire::State;
use schatter_mls::wire::{Act, Frame, Request};
use schatter_mls::{Event, Machine, Out, Status};
use schatter_server::app::{App, Perm};
use zeroize::Zeroizing;

use super::*;

/// By somebody who did not write the server.
#[path = "encrypted_hostile.rs"]
mod hostile;

const TRIAL: &str = "--trial-encrypted-channels";

fn now() -> i64 {
    schatter_server::db::now_ms()
}

/// A server, and a look into it.
async fn watched(dir: Option<std::path::PathBuf>, args: &[&str]) -> (TestServer, Arc<App>) {
    let new = || std::env::temp_dir().join(format!("schatter-test-{}", auth::random_hex::<8>()));
    let dir = dir.unwrap_or_else(new);
    let mut all = vec![
        "schatter".to_owned(),
        "--listen=127.0.0.1:0".to_owned(),
        "--voice-port=0".to_owned(),
        "--voice-ip=127.0.0.1".to_owned(),
        format!("--data-dir={}", dir.display()),
    ];
    if !args.iter().any(|a| a.starts_with("--guest-mode")) {
        all.push("--guest-mode=off".to_owned());
    }
    all.extend(args.iter().map(|a| (*a).to_owned()));
    let bound = Server::bind(Config::parse_from(all)).await.unwrap();
    let app = bound.app.clone();
    let server = TestServer {
        addr: bound.addr,
        claim: bound.claim_token.clone().unwrap_or_default(),
        dir: dir.clone(),
    };
    serving(bound, &dir);
    (server, app)
}

/// A device: its connection, its machine and its disk.
struct Dev {
    c: Client,
    machine: Machine,
    store: BTreeMap<String, Zeroizing<Vec<u8>>>,
    told: Vec<Event>,
    /// Every frame it was sent and nobody looked at yet.
    came: Vec<Value>,
    /// Its clock is so far ahead: a machine that was refused waits a minute.
    ahead: i64,
    /// Its commits are kept here and not sent.
    held: Option<Vec<Request>>,
}

fn machine(
    key: &SigningKey,
    server: &str,
    store: &BTreeMap<String, Zeroizing<Vec<u8>>>,
) -> (Machine, Out) {
    let user = hex::encode(key.verifying_key().to_bytes());
    let key = key.clone();
    let sign = Box::new(move |text: &str| hex::encode(key.sign(text.as_bytes()).to_bytes()));
    let stored = store.iter().map(|(k, v)| (k.clone(), v.clone()));
    Machine::open(server, &user, "native", stored, sign, now()).unwrap()
}

impl Dev {
    /// A connection that has logged in says which device it is.
    async fn of(c: Client, store: BTreeMap<String, Zeroizing<Vec<u8>>>) -> Self {
        let (machine, out) = machine(&c.key, &c.server_id, &store);
        let (told, came) = Default::default();
        let mut dev = Self {
            c,
            machine,
            store,
            told,
            came,
            ahead: 0,
            held: None,
        };
        dev.done(out).await;
        let out = dev.machine.connected(now());
        dev.done(out).await;
        dev
    }

    /// Writes down, sends, tells: in this order.
    async fn done(&mut self, out: Out) {
        for put in out.store {
            match put.value {
                Some(value) => self.store.insert(put.key, value),
                None => self.store.remove(&put.key),
            };
        }
        for request in out.send {
            self.ask(&request).await;
        }
        self.told.extend(out.tell);
    }

    async fn ask(&mut self, request: &Request) {
        if let (Some(held), Request::MlsCommit { .. }) = (&mut self.held, request) {
            held.push(request.clone());
            return;
        }
        self.c.send(serde_json::to_value(request).unwrap()).await;
    }

    /// The next frame, if one comes within a moment. What is the machine's
    /// it is given.
    async fn step(&mut self) -> bool {
        let next = tokio::time::timeout(Duration::from_millis(40), self.c.ws.next()).await;
        let Ok(Some(Ok(msg))) = next else {
            return false;
        };
        let Message::Text(text) = msg else {
            return true;
        };
        let frame: Value = serde_json::from_str(text.as_str()).unwrap();
        let kind = frame["t"].as_str().unwrap().to_owned();
        let named = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        let out = match kind.as_str() {
            "mls_gone" => {
                // What a client does with it: whoever signed it said so.
                let act: Act = serde_json::from_value(frame["act"].clone()).unwrap();
                let payload = auth::act_payload(&self.c.server_id, &act.id, act.ts, &act.act);
                assert!(auth::verify(act.user.as_ref().unwrap(), &payload, &act.sig));
                self.machine.ended(&named(&frame["channel"]), self.now())
            }
            "error" if schatter_proto::is_enc_channel(&named(&frame["ref"])) => {
                self.machine.refused(&named(&frame["ref"]), self.now())
            }
            k if k.starts_with("mls_") => {
                let frame: Frame = serde_json::from_value(frame.clone()).unwrap();
                self.machine.take(frame, self.now())
            }
            _ => Out::default(),
        };
        self.came.push(frame);
        self.done(out).await;
        true
    }

    fn now(&self) -> i64 {
        now() + self.ahead
    }

    fn status(&self, channel: &str) -> Option<Status> {
        self.machine.status(channel)
    }

    fn code(&self, channel: &str) -> Option<String> {
        self.machine.readers(channel).map(|(_, code)| code)
    }

    /// The frames of this kind that came, taken off the pile.
    fn took(&mut self, t: &str) -> Vec<Value> {
        let (took, rest) = std::mem::take(&mut self.came)
            .into_iter()
            .partition(|f| f["t"] == t);
        self.came = rest;
        took
    }

    /// A signed action for the server's list of a channel.
    fn listing(&self, channel: &str, people: &[&str]) -> Act {
        let subjects: Vec<String> = people.iter().map(|p| format!("u:{p}")).collect();
        self.signed(json!({
            "k": "acl_set", "channel": channel, "perm": "view", "subjects": subjects,
        }))
    }

    fn signed(&self, act: Value) -> Act {
        let (id, ts, act) = (auth::random_hex::<10>(), now(), act.to_string());
        let sig = self
            .c
            .sign(&auth::act_payload(&self.c.server_id, &id, ts, &act));
        Act {
            user: None,
            id,
            ts,
            act,
            sig,
        }
    }

    /// Seals and sends. The id, or why not.
    async fn write(&mut self, channel: &str, text: &str) -> Result<String, NotSealed> {
        let id = auth::random_hex::<10>();
        let sealed = self.seal(channel, What::Message, &id, None, text).await?;
        self.send_sealed("send", channel, &id, &sealed).await;
        Ok(id)
    }

    async fn seal(
        &mut self,
        channel: &str,
        what: What,
        id: &str,
        meta: Option<&str>,
        text: &str,
    ) -> Result<Sealed, NotSealed> {
        let (sealed, out) = self.machine.seal(channel, what, id, meta, text, self.now());
        self.done(out).await;
        sealed
    }

    /// `kind` is `send`, `edit` or `eph`.
    async fn send_sealed(&mut self, kind: &str, channel: &str, id: &str, sealed: &Sealed) {
        let (ts, server) = (now(), self.c.server_id.clone());
        let (meta, content) = (&sealed.meta, &sealed.content);
        let payload = match kind {
            "send" => auth::message_payload_v2(&server, channel, id, ts, meta, content),
            "edit" => auth::edit_payload(&server, channel, id, ts, meta, content),
            _ => auth::ephemeral_payload(&server, channel, id, ts, 60, meta, content),
        };
        let sig = self.c.sign(&payload);
        self.c
            .send(json!({
                "t": kind, "channel": channel, "id": id, "ts": ts, "ttl": 60,
                "content": content, "meta": meta, "sig": sig,
            }))
            .await;
    }

    fn open(&self, m: &Value, kind: Kind, new: bool) -> Opened {
        let text = |key: &str| m[key].as_str().unwrap();
        self.machine.open_message(Came {
            channel: text("channel"),
            author: text("author"),
            id: text("id"),
            meta: text("meta"),
            content: text("content"),
            kind,
            new,
        })
    }
}

fn text_of(opened: Opened) -> String {
    match opened {
        Opened::Open { text, .. } => text,
        other => panic!("{other:?}"),
    }
}

/// Lets everybody take what comes, until `done` holds.
async fn until(devs: &mut [&mut Dev], what: &str, mut done: impl FnMut(&mut [&mut Dev]) -> bool) {
    let started = std::time::Instant::now();
    loop {
        let mut any = false;
        for dev in devs.iter_mut() {
            while dev.step().await {
                any = true;
            }
            let out = dev.machine.tick(dev.now());
            dev.done(out).await;
        }
        if !any && done(devs) {
            return;
        }
        // What each of them stands at, and the last it was sent.
        if started.elapsed() > Duration::from_secs(25) {
            let brief = |f: &Value| format!("{} {} {}", f["t"], f["generation"], f["epoch"]);
            let stand = devs.iter().map(|d| {
                let status: Vec<_> = d.machine.channels().map(|c| d.status(c)).collect();
                let came: Vec<_> = d.came.iter().rev().take(8).map(brief).collect();
                format!("{status:?}, last {came:?}, told {:?}", d.told.last())
            });
            panic!("{what}: {:#?}", stand.collect::<Vec<_>>());
        }
    }
}

/// Until nothing comes any more.
async fn settle(devs: &mut [&mut Dev]) {
    until(devs, "quiet", |_| true).await;
}

/// All of them are open, in one group at one epoch.
async fn agree(devs: &mut [&mut Dev], channel: &str) {
    until(devs, "agree", |devs| {
        let code = devs[0].code(channel);
        devs.iter()
            .all(|d| d.status(channel) == Some(Status::Open) && d.code(channel) == code)
    })
    .await;
}

/// What the server holds of a channel's group: generation, epoch and the
/// people in it.
fn group(app: &App, channel: &str) -> ((u32, u64), BTreeSet<String>) {
    let (at, _) = app.db.mls_at(channel).unwrap().unwrap();
    let leaves = app.db.mls_leaves(channel).unwrap();
    let people = leaves.into_iter().map(|l| l.user).collect();
    ((at.generation, at.epoch), people)
}

fn set<const N: usize>(people: [&str; N]) -> BTreeSet<String> {
    people.map(str::to_owned).into()
}

/// The `channel_create` of an encrypted channel, with what its group begins
/// with.
async fn creating(dev: &mut Dev, name: &str) -> (String, Value) {
    let id = schatter_mls::machine::new_channel().unwrap();
    let (state, out) = dev.machine.create(&id, now()).unwrap();
    dev.done(out).await;
    let hash = schatter_mls::Founding::hash(&state).unwrap();
    let act = dev.signed(json!({
        "k": "channel_create", "name": name, "kind": "text", "enc": 2, "id": id, "state": hash,
    }));
    let mut frame = serde_json::to_value(act).unwrap();
    frame["t"] = json!("act");
    frame["state"] = serde_json::to_value(state).unwrap();
    (id, frame)
}

async fn make(dev: &mut Dev, name: &str) -> String {
    let (id, frame) = creating(dev, name).await;
    dev.c.send(frame).await;
    agree(&mut [dev], &id).await;
    id
}

/// The first of `devs` lets `who` in; `all` are then on the list.
async fn let_in(devs: &mut [&mut Dev], channel: &str, who: &[&str], all: &[&str]) {
    let act = devs[0].listing(channel, all);
    let who: Vec<String> = who.iter().map(|w| (*w).to_owned()).collect();
    let at = devs[0].now();
    let out = devs[0].machine.let_in(channel, &who, act, at).unwrap();
    devs[0].done(out).await;
    agree(devs, channel).await;
}

/// Olivia (the owner) with her channel, and the others let in, each with one
/// device.
async fn room(names: &[&str]) -> (TestServer, Arc<App>, String, Vec<Dev>) {
    room_with(&[TRIAL], names, names.len()).await
}

/// The same with these arguments, and only the first `inside` let in.
async fn room_with(
    args: &[&str],
    names: &[&str],
    inside: usize,
) -> (TestServer, Arc<App>, String, Vec<Dev>) {
    let (server, app) = watched(None, args).await;
    let join = Join {
        name: "Olivia",
        claim: Some(&server.claim),
        ..Default::default()
    };
    let (mut owner, _) = Client::connect(&server, new_key(), join).await;
    owner.act(json!({"k": "invite_create"})).await;
    let code = owner.recv_t("invite").await["code"]
        .as_str()
        .unwrap()
        .to_owned();
    let mut devs = vec![Dev::of(owner, BTreeMap::new()).await];
    for name in names {
        let join = Join {
            name,
            invite: Some(&code),
            ..Default::default()
        };
        let (client, verdict) = Client::connect(&server, new_key(), join).await;
        assert_eq!(verdict["t"], "ready");
        devs.push(Dev::of(client, BTreeMap::new()).await);
    }
    {
        let mut all: Vec<&mut Dev> = devs.iter_mut().collect();
        settle(&mut all).await;
    }
    let channel = make(&mut devs[0], "secret").await;
    if inside > 0 {
        let ids: Vec<String> = devs[..=inside].iter().map(|d| d.c.id.clone()).collect();
        let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
        let mut in_it: Vec<&mut Dev> = devs[..=inside].iter_mut().collect();
        let_in(&mut in_it, &channel, &ids[1..], &ids).await;
    }
    for dev in &mut devs {
        dev.came.clear();
        dev.told.clear();
    }
    (server, app, channel, devs)
}

/// Another connection of somebody, as the same device or a new one.
async fn back(
    server: &TestServer,
    key: &SigningKey,
    store: BTreeMap<String, Zeroizing<Vec<u8>>>,
) -> Dev {
    let (client, verdict) = again(server, key, "x").await;
    assert_eq!(verdict["t"], "ready");
    Dev::of(client, store).await
}

/// The error that answers what was just sent.
async fn refusal(dev: &mut Dev) -> Value {
    for _ in 0..100 {
        dev.step().await;
        if let Some(at) = dev.came.iter().position(|f| f["t"] == "error") {
            return dev.came.remove(at);
        }
    }
    panic!("nothing was refused");
}

#[tokio::test(flavor = "multi_thread")]
async fn people_come_write_and_go() {
    let (server, app, channel, mut devs) = room(&["Mia", "Max"]).await;
    let [olivia, mia, max] = &mut devs[..] else {
        unreachable!()
    };
    let ids = [&olivia.c.id, &mia.c.id, &max.c.id].map(Clone::clone);
    assert_eq!(group(&app, &channel).1, ids.clone().into());

    // Written by one and opened by the others, and the server has none of it.
    let first = mia.write(&channel, "the harbour at nine").await.unwrap();
    settle(&mut [olivia, mia, max]).await;
    let m = max.took("message")[0]["m"].clone();
    assert_eq!(
        text_of(max.open(&m, Kind::Message, true)),
        "the harbour at nine"
    );
    let stored: String = database(&server)
        .query_row(
            "SELECT content || meta FROM messages WHERE id = ?1",
            [&first],
            |r| r.get(0),
        )
        .unwrap();
    assert!(!stored.contains("harbour"), "{stored}");

    // An edit, under both epochs' keys; an answer; a reaction; one that is
    // not kept.
    let Opened::Open { written, .. } = mia.open(&m, Kind::Message, false) else {
        panic!()
    };
    let edit = mia
        .seal(&channel, What::Edit { of: written }, &first, None, "at ten")
        .await
        .unwrap();
    mia.send_sealed("edit", &channel, &first, &edit).await;
    let answer = auth::random_hex::<10>();
    let re = json!({"re": first}).to_string();
    let sealed = max
        .seal(&channel, What::Message, &answer, Some(&re), "fine")
        .await
        .unwrap();
    assert!(sealed.meta.contains(&first));
    max.send_sealed("send", &channel, &answer, &sealed).await;
    let passing = auth::random_hex::<10>();
    let sealed = mia
        .seal(
            &channel,
            What::Ephemeral,
            &passing,
            None,
            "the code is 4711",
        )
        .await
        .unwrap();
    mia.send_sealed("eph", &channel, &passing, &sealed).await;
    settle(&mut [olivia, mia, max]).await;
    let mut edited = olivia.took("edited")[0].clone();
    edited["author"] = json!(mia.c.id);
    assert_eq!(text_of(olivia.open(&edited, Kind::Edit, true)), "at ten");
    let eph = olivia.took("eph")[0]["e"].clone();
    assert_eq!(
        text_of(olivia.open(&eph, Kind::Ephemeral, true)),
        "the code is 4711"
    );
    assert_eq!(mia.took("eph_sent")[0]["to"], 2);
    let ts = now();
    let sig = max.c.sign(&auth::react_payload(
        &max.c.server_id,
        &channel,
        &first,
        ts,
        true,
        "👍",
    ));
    max.c
        .send(json!({"t": "react", "channel": channel, "id": first, "emoji": "👍", "on": true, "ts": ts, "sig": sig}))
        .await;
    settle(&mut [olivia, mia, max]).await;
    assert_eq!(mia.took("reaction").len(), 1);
    for dev in [&mut *olivia, &mut *mia, &mut *max] {
        assert_eq!(dev.took("error"), Vec::<Value>::new());
    }

    // A second device of somebody who is in comes by itself, and reads what
    // is written from then on.
    let mut second = back(&server, &max.c.key, BTreeMap::new()).await;
    agree(&mut [olivia, mia, max, &mut second], &channel).await;
    assert!(
        max.told
            .iter()
            .any(|e| matches!(e, Event::Device { gone: false, .. }))
    );
    let before = json!({"t": "history", "channel": channel});
    second.c.send(before.clone()).await;
    settle(&mut [&mut second]).await;
    let page = second.took("history");
    let old = second.open(&page[0]["messages"][0], Kind::Edit, false);
    assert_eq!(old, Opened::Shut { why: Shut::NoKey });
    olivia.write(&channel, "all here").await.unwrap();
    settle(&mut [olivia, mia, max, &mut second]).await;
    let m = second.took("message")[0]["m"].clone();
    assert_eq!(text_of(second.open(&m, Kind::Message, true)), "all here");

    // It is taken back: somebody else's device takes it out of the group.
    let (key, ts) = (second.machine.device().key.clone(), now());
    let sig = max.c.sign(&schatter_proto::device_del_payload(
        &max.c.server_id,
        &key,
        ts,
    ));
    max.c
        .send(json!({"t": "mls_device_del", "key": key, "ts": ts, "sig": sig}))
        .await;
    until(&mut [olivia, mia, max], "the device goes", |_| {
        app.db.mls_leaves(&channel).unwrap().len() == 3
    })
    .await;
    agree(&mut [olivia, mia, max], &channel).await;
    drop(second);

    // Whoever leaves the server is out of the group as well.
    let out = max.signed(json!({"k": "leave"}));
    let mut frame = serde_json::to_value(&out).unwrap();
    frame["t"] = json!("act");
    max.c.send(frame).await;
    until(&mut [olivia, mia], "who left goes", |_| {
        group(&app, &channel).1 == set([&ids[0], &ids[1]])
    })
    .await;
    agree(&mut [olivia, mia], &channel).await;
    // By their own word, which the others were shown.
    let due = olivia
        .took("mls_due")
        .into_iter()
        .chain(mia.took("mls_due"));
    let due: Vec<Value> = due.filter(|d| d["users"][0] == ids[2].as_str()).collect();
    assert_eq!(due[0]["act"]["user"], ids[2].as_str());

    // Deleted: whoever was in it is shown by whom, and the id is used up.
    olivia
        .c
        .act(json!({"k": "channel_delete", "id": channel}))
        .await;
    settle(&mut [olivia, mia]).await;
    assert_eq!(mia.status(&channel), Some(Status::Closed));
    assert_eq!(mia.took("channel_deleted").len(), 1);
    for table in [
        "mls_groups",
        "mls_leaves",
        "mls_log",
        "mls_people",
        "mls_waiting",
        "messages",
    ] {
        let n: i64 = database(&server)
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 0, "{table}");
    }
    let (_, mut frame) = creating(olivia, "again").await;
    let mut act: Value = serde_json::from_str(frame["act"].as_str().unwrap()).unwrap();
    act["id"] = json!(channel);
    let act = olivia.signed(act);
    for (key, value) in serde_json::to_value(act).unwrap().as_object().unwrap() {
        frame[key] = value.clone();
    }
    olivia.c.send(frame).await;
    assert_eq!(
        refusal(olivia).await["message"],
        "There was a channel with that id."
    );
}

/// What the server holds of a channel, to see that nothing of it changed.
fn held(server: &TestServer, app: &App, channel: &str) -> Value {
    let audit: i64 = database(server)
        .query_row("SELECT COUNT(*) FROM audit_log", [], |r| r.get(0))
        .unwrap();
    let list = app.db.mls_list(channel).unwrap();
    json!([
        group(app, channel).0,
        list,
        audit,
        app.db.mls_leaves(channel).unwrap().len()
    ])
}

/// The code of the error that answers `frame`.
async fn code_for(dev: &mut Dev, frame: Value) -> String {
    dev.c.send(frame).await;
    refusal(dev).await["code"].as_str().unwrap().to_owned()
}

/// Every request about a channel that is for whoever reads it.
fn reading(dev: &Dev, channel: &str, message: &str) -> Vec<Value> {
    let c = &dev.c;
    let (ts, id, server) = (now(), auth::random_hex::<10>(), &c.server_id);
    let meta = json!({"enc": 2, "g": 1, "ep": 1, "k": "ab".repeat(16)}).to_string();
    let edit = json!({"enc": 2, "g": 1, "ep": 1, "k": "ab".repeat(16), "og": 1, "oep": 1});
    let edit = edit.to_string();
    use base64::Engine as _;
    let content = base64::engine::general_purpose::STANDARD.encode([7u8; 128 + 40]);
    let sign = |payload: String| c.sign(&payload);
    let b64 = "AAAA";
    vec![
        json!({"t": "history", "channel": channel}),
        json!({"t": "history", "channel": channel, "around": message}),
        json!({"t": "messages_get", "channel": channel, "ids": [message]}),
        json!({"t": "reactions_get", "id": message}),
        json!({"t": "read", "channel": channel, "seq": 1}),
        json!({"t": "notify_set", "scope": channel, "level": "all"}),
        json!({"t": "send", "channel": channel, "id": id, "ts": ts, "content": content, "meta": meta,
            "sig": sign(auth::message_payload_v2(server, channel, &id, ts, &meta, &content))}),
        json!({"t": "edit", "channel": channel, "id": message, "ts": ts, "content": content, "meta": edit,
            "sig": sign(auth::edit_payload(server, channel, message, ts, &edit, &content))}),
        json!({"t": "eph", "channel": channel, "id": id, "ts": ts, "ttl": 60, "content": content, "meta": meta,
            "sig": sign(auth::ephemeral_payload(server, channel, &id, ts, 60, &meta, &content))}),
        json!({"t": "react", "channel": channel, "id": message, "emoji": "👍", "on": true, "ts": ts,
            "sig": sign(auth::react_payload(server, channel, message, ts, true, "👍"))}),
        json!({"t": "delete", "channel": channel, "id": message, "ts": ts,
            "sig": sign(auth::delete_payload(server, channel, message, ts))}),
        json!({"t": "file_begin", "channel": channel, "id": id, "size": 1, "sha256": "ab".repeat(32)}),
        json!({"t": "table_join", "channel": channel, "id": id}),
        json!({"t": "voice_join", "channel": channel, "sdp": "v=0"}),
        json!({"t": "mls_packages", "channel": channel, "users": [c.id]}),
        json!({"t": "mls_group", "channel": channel}),
        json!({"t": "mls_log", "channel": channel, "generation": 1, "epoch": 0}),
        json!({"t": "mls_commit", "channel": channel, "generation": 1, "epoch": 1, "commit": b64, "info": b64}),
        json!({"t": "mls_restart", "channel": channel, "generation": 2, "sig": "ab".repeat(64),
            "state": {"info": b64, "tree": b64}}),
        json!({"t": "mls_bad", "channel": channel, "generation": 1, "epoch": 0, "hash": "ab".repeat(32)}),
    ]
}

/// Who runs the server and is not on the list sees the row, and who is on
/// it, and nothing of what is in it, on any way there is. Somebody else does
/// not see that it is there.
#[tokio::test(flavor = "multi_thread")]
async fn seeing_is_not_reading() {
    let (server, app, channel, mut devs) = room_with(&[TRIAL], &["Mia", "Ada", "Mo"], 1).await;
    let [olivia, mia, ada, mo] = &mut devs[..] else {
        unreachable!()
    };
    olivia
        .c
        .act(json!({"k": "role", "user": ada.c.id, "role": "admin"}))
        .await;
    olivia
        .c
        .act(json!({"k": "role", "user": mo.c.id, "role": "mod"}))
        .await;
    olivia.c.act(json!({"k": "tables", "on": true})).await;
    let message = mia.write(&channel, "between us").await.unwrap();
    settle(&mut [olivia, mia, ada, mo]).await;
    assert_eq!(
        app.audience(&channel).unwrap(),
        set([&olivia.c.id, &mia.c.id]).into_iter().collect()
    );
    for (who, sees) in [(&ada.c.id, true), (&mo.c.id, false)] {
        let who = app.db.user(who).unwrap().unwrap();
        assert!(
            Perm::ALL
                .into_iter()
                .all(|perm| !app.allowed(&who, perm, &channel))
        );
        assert_eq!(app.sees(&who, &channel), sees);
    }

    let ready = ada.took("ready").pop().unwrap();
    let row = channel_named(&ready, "secret").unwrap();
    assert_eq!(
        (&row["can"], &row["last_seq"], &row["read_seq"]),
        (&json!([]), &json!(0), &Value::Null)
    );
    assert!(channel_named(&mo.took("ready").pop().unwrap(), "secret").is_none());
    let heads: Vec<Value> = ada.took("mls_state");
    assert!(heads.is_empty() && ada.took("message").is_empty());
    for dev in [&mut *ada, &mut *mo] {
        for frame in reading(dev, &channel, &message) {
            let kind = frame["t"].clone();
            let code = code_for(dev, frame).await;
            assert_eq!(code, "not_found", "{kind}");
        }
        dev.came.clear();
    }
    // Nor one that reads it does what there is not here.
    for frame in reading(mia, &channel, &message) {
        if ["file_begin", "table_join"].contains(&frame["t"].as_str().unwrap()) {
            assert_eq!(code_for(mia, frame).await, "encrypted");
        }
    }

    // Nobody lets themselves in by being an admin, nor others.
    let (o, m, a) = (olivia.c.id.clone(), mia.c.id.clone(), ada.c.id.clone());
    let listing = |people: &[&String]| {
        let people: Vec<String> = people.iter().map(|p| format!("u:{p}")).collect();
        json!({"k": "acl_set", "channel": channel, "perm": "view", "subjects": people})
    };
    assert_eq!(ada.c.refused(listing(&[&o, &m, &a])).await, "forbidden");
    // Nor the owner, who keeps it, without their device doing it.
    assert_eq!(
        olivia.c.refused(listing(&[&o, &m, &a])).await,
        "bad_request"
    );
    // A list there has to be, and of people: an empty one would be none.
    for subjects in [
        json!(null),
        json!([]),
        json!(["r:member"]),
        json!([format!("u:{o}"), "r:admin"]),
        json!([format!("u:{}", "ab".repeat(32))]),
        json!([o]),
    ] {
        let act = json!({"k": "acl_set", "channel": channel, "perm": "view", "subjects": subjects});
        assert_eq!(ada.c.refused(act).await, "bad_request", "{subjects}");
    }
    assert_eq!(mo.c.refused(listing(&[&o])).await, "not_found");
    assert_eq!(app.db.mls_list(&channel).unwrap(), set([&o, &m]));

    // The log of what was done names the channel to who sees it alone.
    for (dev, shown) in [(&mut *ada, true), (&mut *mo, false)] {
        dev.c.send(json!({"t": "audit_get", "limit": 100})).await;
        let entries = dev.c.recv_t("audit").await.to_string();
        assert_eq!(entries.contains(&channel), shown);
        assert!(!entries.contains("between us"));
    }

    // What is an admin's: its name, who is in it, and its end.
    ada.c
        .send(json!({"t": "acl_get", "channel": channel}))
        .await;
    let list = ada.c.recv_t("acl").await["lists"]["view"]
        .as_array()
        .unwrap()
        .len();
    assert_eq!(list, 2);
    assert_eq!(
        code_for(mo, json!({"t": "acl_get", "channel": channel})).await,
        "forbidden"
    );
    ada.c
        .acted(json!({"k": "channel_update", "id": channel, "name": "renamed"}))
        .await;
    ada.c.acted(listing(&[&o])).await;
    until(&mut [olivia, mia], "Mia is out", |_| {
        group(&app, &channel).1 == set([&o])
    })
    .await;
    assert_eq!(mia.status(&channel), Some(Status::Closed));
    assert!(channel_named(&mia.took("ready").pop().unwrap(), "renamed").is_none());
    for frame in reading(mia, &channel, &message) {
        assert_eq!(code_for(mia, frame).await, "not_found");
    }
    ada.c
        .acted(json!({"k": "channel_delete", "id": channel}))
        .await;
    settle(&mut [olivia]).await;
    assert_eq!(olivia.status(&channel), Some(Status::Closed));

    // Who was not here when it happened is shown by whom as they come back:
    // Mia was taken out before it was deleted.
    let was = mia.c.key.clone();
    let mut mia = back(&server, &was, BTreeMap::new()).await;
    settle(&mut [&mut mia]).await;
    let gone = mia.took("mls_gone");
    assert_eq!(gone.len(), 1);
    assert_eq!(gone[0]["act"]["user"], a.as_str());
    assert!(gone[0]["act"]["act"].as_str().unwrap().contains("acl_set"));
}

/// A connection that did not say which device it is, which is every client
/// from before, is told nothing of such a channel, whatever happens there.
#[tokio::test(flavor = "multi_thread")]
async fn older_clients_are_not_told() {
    let (server, _app, channel, mut devs) = room(&["Mia"]).await;
    let [olivia, mia] = &mut devs[..] else {
        unreachable!()
    };
    let (mut old, ready) = again(&server, &olivia.c.key, "Olivia").await;
    assert!(!ready.to_string().contains(&channel));

    let message = mia.write(&channel, "hello").await.unwrap();
    settle(&mut [olivia, mia]).await;
    olivia
        .c
        .send(json!({"t": "read", "channel": channel, "seq": 1_000}))
        .await;
    olivia
        .c
        .send(json!({"t": "notify_set", "scope": channel, "level": "none"}))
        .await;
    olivia
        .c
        .act(json!({"k": "channel_update", "id": channel, "topic": "quiet"}))
        .await;
    olivia.c.delete(&channel, &message).await;
    settle(&mut [olivia, mia]).await;
    assert_eq!(olivia.took("read").len() + olivia.took("notify").len(), 2);
    let act = olivia.listing(&channel, &[&olivia.c.id.clone()]);
    let out = olivia
        .machine
        .take_out(&channel, std::slice::from_ref(&mia.c.id), act, now())
        .unwrap();
    olivia.done(out).await;
    settle(&mut [olivia, mia]).await;

    // What it asks for by itself is not there either, and the list of what
    // was done leaves it out.
    for frame in [
        json!({"t": "history", "channel": channel}),
        json!({"t": "acl_get", "channel": channel}),
        json!({"t": "notify_set", "scope": channel, "level": "all"}),
    ] {
        old.send(frame).await;
        assert_eq!(old.recv_t("error").await["code"], "not_found");
    }
    for act in [
        json!({"k": "channel_delete", "id": channel}),
        json!({"k": "channel_update", "id": channel, "name": "x"}),
        json!({"k": "acl_set", "channel": channel, "perm": "view", "subjects": [format!("u:{}", olivia.c.id)]}),
        json!({"k": "acl_set", "channel": channel, "perm": "send", "subjects": ["r:mod"]}),
    ] {
        assert_eq!(old.refused(act).await, "not_found");
    }
    old.send(json!({"t": "audit_get", "limit": 100})).await;
    loop {
        let frame = old.recv().await;
        assert!(!frame.to_string().contains(&channel), "{frame}");
        if frame["t"] == "audit" {
            break;
        }
    }
    // And a new `ready` leaves it out, whatever brought it.
    olivia
        .c
        .act(json!({"k": "channel_create", "name": "plain", "kind": "text"}))
        .await;
    let ready = old.recv_t("ready").await;
    assert!(channel_named(&ready, "plain").is_some());
    assert!(!ready.to_string().contains(&channel));
}

/// Without the operator's switch there is none of it, and with it taken
/// away again nobody is told of what there was.
#[tokio::test(flavor = "multi_thread")]
async fn off_unless_the_operator_tries_it() {
    let (server, app, channel, mut devs) = room(&["Mia"]).await;
    let listed = json!("mls");
    let features = |app: &App| serde_json::to_value(app.server_info().features).unwrap();
    assert!(features(&app).as_array().unwrap().contains(&listed));
    let mia = devs.pop().unwrap();
    let olivia = devs.pop().unwrap();
    let dir = server.dir.clone();
    drop((app, devs));
    stop(&dir).await;

    let (off, app) = watched(Some(dir), &[]).await;
    assert!(!features(&app).as_array().unwrap().contains(&listed));
    let (client, ready) = again(&off, &olivia.c.key, "Olivia").await;
    assert!(!ready.to_string().contains(&channel));
    let (machine, _) = machine(&olivia.c.key, &client.server_id, &olivia.store);
    let mut olivia = Dev {
        c: client,
        machine,
        ..olivia
    };
    let key = olivia.machine.device().key.clone();
    let mut asked = reading(&olivia, &channel, &"ab".repeat(10));
    asked.retain(|f| f["t"].as_str().unwrap().starts_with("mls_"));
    asked.push(json!({"t": "mls_hello", "key": key}));
    asked.push(json!({"t": "mls_device_del", "key": key, "ts": now(), "sig": ""}));
    for frame in asked {
        assert_eq!(
            code_for(&mut olivia, frame.clone()).await,
            "unsupported",
            "{frame}"
        );
    }
    let (_, frame) = creating(&mut olivia, "more").await;
    assert_eq!(code_for(&mut olivia, frame).await, "unsupported");
    let n = app.db.channel_count().unwrap();
    assert_eq!(n, 3, "two to begin with, and the one from before");
    drop(mia);
}

/// Takes the commit a machine just made before it goes out.
async fn commit_of(dev: &mut Dev, channel: &str) -> Value {
    for _ in 0..200 {
        dev.step().await;
        let out = dev.machine.tick(dev.now());
        dev.done(out).await;
        if let Some(commit) = dev.held.as_mut().and_then(Vec::pop) {
            let frame = serde_json::to_value(commit).unwrap();
            assert_eq!(frame["channel"], channel);
            return frame;
        }
    }
    panic!("no commit");
}

/// Commits no honest device makes, each refused, with everything as it was
/// before: the group, the list, and what is logged.
#[tokio::test(flavor = "multi_thread")]
async fn a_commit_nobody_may_make() {
    let args = [TRIAL, "--guest-mode=on"];
    let (server, app) = watched(None, &args).await;
    let join = Join {
        name: "Olivia",
        claim: Some(&server.claim),
        ..Default::default()
    };
    let (mut owner, _) = Client::connect(&server, new_key(), join).await;
    owner.act(json!({"k": "invite_create"})).await;
    let code = owner.recv_t("invite").await["code"]
        .as_str()
        .unwrap()
        .to_owned();
    let mut olivia = Dev::of(owner, BTreeMap::new()).await;
    let mut others = Vec::new();
    for name in ["Mia", "Max", "Gus", "Ben"] {
        let join = Join {
            name,
            invite: Some(&code),
            ..Default::default()
        };
        let (client, _) = Client::connect(&server, new_key(), join).await;
        if name != "Gus" {
            olivia
                .c
                .act(json!({"k": "role", "user": client.id, "role": "regular"}))
                .await;
        }
        others.push(Dev::of(client, BTreeMap::new()).await);
    }
    let [mia, max, gus, ben] = &mut others[..] else {
        unreachable!()
    };
    settle(&mut [&mut olivia, mia, max, gus, ben]).await;
    let channel = make(&mut olivia, "secret").await;
    let ids = [&olivia, mia, max, gus, ben].map(|d| d.c.id.clone());
    let [o, m, x, g, b] = ids.each_ref().map(String::as_str);
    let_in(&mut [&mut olivia, mia, max], &channel, &[m, x], &[o, m, x]).await;
    let before = held(&server, &app, &channel);
    for dev in [&mut olivia, &mut *mia, &mut *max] {
        dev.held = Some(Vec::new());
        dev.came.clear();
    }
    let refused = async |dev: &mut Dev, frame: &Value| {
        dev.came.clear();
        dev.c.send(frame.clone()).await;
        let error = refusal(dev).await;
        assert_eq!(error["ref"], channel.as_str(), "{error}");
        assert_eq!(held(&server, &app, &channel), before, "{error}");
        dev.ahead += 61_000;
        format!(
            "{}: {}",
            error["code"].as_str().unwrap(),
            error["message"].as_str().unwrap()
        )
    };

    // Somebody is taken out who is on the list, by who is no keeper: a
    // server that lies could have a machine make it.
    let due = Frame::MlsDue {
        channel: channel.clone(),
        users: vec![x.into()],
        devices: vec![],
        act: None,
    };
    let out = mia.machine.take(due, now());
    mia.done(out).await;
    let frame = commit_of(mia, &channel).await;
    assert_eq!(
        refused(mia, &frame).await,
        "bad_request: There is no reason to take that device out."
    );
    // The same from a device that did not make it.
    assert_eq!(
        refused(max, &frame).await,
        "bad_request: Another device made that commit."
    );

    // Fresh keys without a reason.
    let at = mia.now();
    let out = mia.machine.bad_commit(&channel, |_| false, at);
    mia.done(out).await;
    let fresh = commit_of(mia, &channel).await;
    assert_eq!(
        refused(mia, &fresh).await,
        "bad_request: There is no reason for that yet."
    );

    // Let in by a keeper: who is not on the list that came with it, and a
    // guest.
    for (who, list, why) in [
        (
            b,
            vec![o, m, x],
            "bad_request: Somebody is not on the list, or no device of theirs.",
        ),
        (g, vec![o, m, x, g], "guest: Guests cannot be let in."),
    ] {
        let (act, at) = (olivia.listing(&channel, &list), olivia.now());
        let out = olivia
            .machine
            .let_in(&channel, &[who.to_owned()], act, at)
            .unwrap();
        olivia.done(out).await;
        let frame = commit_of(&mut olivia, &channel).await;
        assert_eq!(refused(&mut olivia, &frame).await, why);
    }

    // What would be taken, and each part of it that is wrong.
    let (act, at) = (olivia.listing(&channel, &[o, m, x, b]), olivia.now());
    let out = olivia
        .machine
        .let_in(&channel, &[b.to_owned()], act, at)
        .unwrap();
    olivia.done(out).await;
    let good = commit_of(&mut olivia, &channel).await;
    let mut wrong = Vec::new();
    let mut with = |key: &str, value: Value| {
        let mut frame = good.clone();
        frame[key] = value;
        wrong.push(frame);
    };
    with("info", fresh["info"].clone());
    with("commit", fresh["commit"].clone());
    with("welcome", Value::Null);
    with("welcome", good["info"].clone());
    let mut bent = good["commit"].as_str().unwrap().to_owned().into_bytes();
    bent[200] = if bent[200] == b'A' { b'B' } else { b'A' };
    with("commit", json!(String::from_utf8(bent).unwrap()));
    for act in [
        // Of another channel, another thing, and what nobody signed.
        olivia.listing(&"ab".repeat(16), &[o, m, x, b]),
        olivia
            .signed(json!({"k": "acl_set", "channel": channel, "perm": "send", "subjects": null})),
        olivia.signed(json!({"k": "channel_delete", "id": channel})),
        Act {
            sig: "ab".repeat(64),
            ..olivia.listing(&channel, &[o, m, x, b])
        },
        mia.listing(&channel, &[o, m, x, b]),
    ] {
        with("act", serde_json::to_value(act).unwrap());
    }
    // An action that was done before does not carry this one along.
    let said = olivia.signed(json!({"k": "channel_update", "id": channel, "topic": "x"}));
    let mut again = serde_json::to_value(&said).unwrap();
    again["t"] = json!("act");
    olivia.c.send(again).await;
    settle(&mut [&mut olivia, mia, max, gus, ben]).await;
    let before = held(&server, &app, &channel);
    let twice = Act {
        id: said.id,
        ..olivia.listing(&channel, &[o, m, x, b])
    };
    let payload = auth::act_payload(&olivia.c.server_id, &twice.id, twice.ts, &twice.act);
    let twice = Act {
        sig: olivia.c.sign(&payload),
        ..twice
    };
    with("act", serde_json::to_value(twice).unwrap());
    for frame in wrong {
        // Paid for from the same budget: made full again for each.
        olivia.came.clear();
        olivia.c.send(frame).await;
        let error = refusal(&mut olivia).await;
        assert_ne!(error["code"], "rate_limited");
        assert_eq!(held(&server, &app, &channel), before, "{error}");
    }

    // As it was made it is taken, and then once.
    olivia.c.send(good.clone()).await;
    until(&mut [&mut olivia, mia, max, gus, ben], "Ben is in", |_| {
        group(&app, &channel).1 == set([o, m, x, b])
    })
    .await;
    olivia.came.clear();
    olivia.c.send(good).await;
    settle(&mut [&mut olivia]).await;
    assert_eq!(olivia.took("mls_stale").len(), 1);
    assert!(olivia.took("error").is_empty());
    assert_eq!(group(&app, &channel).0, (1, 2));
}

/// Frames no client makes: each is refused, and the connection and everyone
/// else go on.
#[tokio::test(flavor = "multi_thread")]
async fn frames_that_make_no_sense() {
    let (server, app, channel, mut devs) = room(&["Mia"]).await;
    let [olivia, mia] = &mut devs[..] else {
        unreachable!()
    };
    let before = held(&server, &app, &channel);
    let key = mia.machine.device().key.clone();
    let others = olivia.machine.device().clone();
    let big = "A".repeat(340_000);
    let commit = |commit: &str, info: &str| {
        json!({"t": "mls_commit", "channel": channel, "generation": 1, "epoch": 1,
            "commit": commit, "info": info})
    };
    let end = u64::MAX;
    let mut frames = vec![
        // A connection is one device, and nobody is somebody else's.
        json!({"t": "mls_hello", "key": "ab".repeat(32)}),
        json!({"t": "mls_hello", "key": others.key}),
        json!({"t": "mls_hello", "key": "x"}),
        json!({"t": "mls_hello"}),
        json!({"t": "mls_hello", "key": 7}),
        json!({"t": "mls_nothing"}),
        json!({"t": "mls_device", "key": others.key, "kind": others.kind, "ts": others.ts,
            "sig": others.sig, "package": "AAAA"}),
        json!({"t": "mls_device", "key": key, "kind": "toaster", "ts": 1, "sig": "", "package": "AAAA"}),
        json!({"t": "mls_device", "key": key, "kind": "web", "ts": -1, "sig": "", "package": big}),
        json!({"t": "mls_device_del", "key": others.key, "ts": now(), "sig": "ab".repeat(64)}),
        json!({"t": "mls_device_del", "key": key, "ts": now(), "sig": "ab".repeat(64)}),
        json!({"t": "mls_device_del", "key": key, "ts": now() + 3_600_000, "sig": "ab".repeat(64)}),
        json!({"t": "mls_device_del", "key": key, "ts": i64::MIN, "sig": ""}),
        // Not a keeper's.
        json!({"t": "mls_packages", "channel": channel, "users": [olivia.c.id]}),
        json!({"t": "mls_log", "channel": channel, "generation": -1, "epoch": 0}),
        json!({"t": "mls_log", "channel": channel, "generation": 1, "epoch": 1.5}),
        json!({"t": "mls_log", "channel": "x", "generation": 1, "epoch": 0}),
        json!({"t": "mls_group", "channel": big}),
        json!({"t": "mls_bad", "channel": channel, "generation": 1, "epoch": end, "hash": ""}),
        json!({"t": "mls_restart", "channel": channel, "generation": 2, "sig": "",
            "state": {"info": "AAAA", "tree": "AAAA"}}),
        json!({"t": "mls_restart", "channel": channel, "generation": 2, "sig": ""}),
        commit("", ""),
        commit("=", "AAAA"),
        commit("AAAB", "AAAA"),
        commit(&big, "AAAA"),
        commit("AAAA", &big[..20_000]),
        commit(&"[".repeat(1000), "AAAA"),
    ];
    // Bytes that are base64 and nothing else, and some that begin as the
    // library's own messages do.
    use base64::Engine as _;
    let b64 = |bytes: &[u8]| base64::engine::general_purpose::STANDARD.encode(bytes);
    for start in [&[0u8, 1, 0, 1][..], &[0, 1, 0, 4], &[0xff; 4]] {
        let bytes: Vec<u8> = start
            .iter()
            .copied()
            .chain((0..3000).map(|n| (n * 7) as u8))
            .collect();
        frames.push(commit(&b64(&bytes), &b64(&bytes)));
    }
    for frame in frames {
        mia.came.clear();
        let text = frame.to_string();
        let code = code_for(mia, frame).await;
        let codes = [
            "bad_request",
            "not_found",
            "bad_signature",
            "mls_refused",
            "forbidden",
        ];
        assert!(
            codes.contains(&code.as_str()),
            "{code}: {}",
            &text[..text.len().min(200)]
        );
        assert_eq!(held(&server, &app, &channel), before);
    }
    // Asked for an epoch that is still to come, or a group: nothing, and
    // nothing ends.
    for (generation, epoch) in [(1, end), (7, 0), (u32::MAX, end), (0, 0)] {
        mia.c.send(json!({"t": "mls_log", "channel": channel, "generation": generation, "epoch": epoch})).await;
        let log = mia.c.recv_t("mls_log").await;
        assert_eq!(log["commits"], json!([]));
    }
    // Of its own it says what it likes, and no more than a minute's worth.
    let mut said = Vec::new();
    for _ in 0..12 {
        let frame = json!({"t": "mls_device", "key": key, "kind": "web", "ts": 1, "sig": "", "package": "AAAA"});
        said.push(code_for(mia, frame).await);
    }
    assert!(said.iter().all(|c| c == "bad_request"), "{said:?}");
    mia.write(&channel, "still here").await.unwrap();
    settle(&mut [olivia, mia]).await;
    assert_eq!(olivia.took("message").len(), 1);
}

/// What is no encrypted channel, and what does not go into one.
#[tokio::test(flavor = "multi_thread")]
async fn what_goes_into_which_channel() {
    let (_server, app, channel, mut devs) = room(&["Mia"]).await;
    let [olivia, mia] = &mut devs[..] else {
        unreachable!()
    };
    let plain = app.db.channels(&olivia.c.id, 0).unwrap();
    let plain = plain.iter().find(|c| c.id.len() == 24).unwrap().id.clone();

    // Made with what does not belong together.
    let (id, good) = creating(olivia, "second").await;
    let said: Value = serde_json::from_str(good["act"].as_str().unwrap()).unwrap();
    let (_, other) = creating(olivia, "third").await;
    let channels = app.db.channel_count().unwrap();
    let mut wrong = Vec::new();
    for (key, value) in [
        ("kind", json!("voice")),
        ("kind", json!("dm")),
        ("enc", json!(1)),
        ("enc", json!(null)),
        ("id", json!("ab".repeat(12))),
        ("id", json!("AB".repeat(16))),
        ("id", json!("ab".repeat(16))),
        ("id", json!(null)),
        ("id", json!(channel)),
        ("state", json!("ab".repeat(32))),
        ("state", json!(null)),
        ("view", json!([format!("u:{}", mia.c.id)])),
        ("view", json!(["r:member"])),
        ("name", json!("")),
    ] {
        let mut act = said.clone();
        act[key] = value;
        wrong.push((act, Some(good["state"].clone())));
    }
    wrong.push((said.clone(), None));
    wrong.push((said.clone(), Some(other["state"].clone())));
    for (act, state) in wrong {
        let mut frame = serde_json::to_value(olivia.signed(act.clone())).unwrap();
        frame["t"] = json!("act");
        frame["state"] = json!(state);
        let code = code_for(olivia, frame).await;
        assert!(
            ["bad_request", "encrypted", "mls_refused"].contains(&code.as_str()),
            "{code} {act}"
        );
        assert_eq!(app.db.channel_count().unwrap(), channels, "{act}");
    }
    // By who may make none, and with a group of somebody else's.
    assert_eq!(code_for(mia, good.clone()).await, "bad_signature");
    let mut stolen = serde_json::to_value(mia.signed(said.clone())).unwrap();
    stolen["t"] = json!("act");
    stolen["state"] = good["state"].clone();
    assert_eq!(code_for(mia, stolen.clone()).await, "forbidden");
    olivia
        .c
        .acted(json!({"k": "role", "user": mia.c.id, "role": "admin"}))
        .await;
    assert_eq!(code_for(mia, stolen).await, "mls_refused");
    olivia.c.send(good).await;
    agree(&mut [olivia], &id).await;

    // Written in the clear, or sealed as in a conversation.
    use base64::Engine as _;
    let sealed = base64::engine::general_purpose::STANDARD.encode([7u8; 128 + 40]);
    let k = "ab".repeat(16);
    let at = group(&app, &channel).0;
    let right = json!({"enc": 2, "g": at.0, "ep": at.1, "k": k});
    let with = |key: &str, value: Value| {
        let mut meta = right.clone();
        meta[key] = value;
        meta.to_string()
    };
    let text = "in the clear".to_owned();
    for (channel, content, meta) in [
        (&channel, &text, None),
        (&channel, &text, Some(right.to_string())),
        (&channel, &sealed, None),
        (&channel, &sealed, Some(r#"{"enc":1}"#.to_owned())),
        (&channel, &sealed, Some(with("files", json!([])))),
        (&channel, &sealed, Some(with("at", json!([mia.c.id])))),
        (&channel, &sealed, Some(with("all", json!(true)))),
        (&channel, &sealed, Some(with("og", json!(1)))),
        (&channel, &sealed, Some(with("k", json!("short")))),
        (&channel, &sealed, Some(with("ep", json!("1")))),
        (&plain, &sealed, Some(right.to_string())),
    ] {
        for kind in ["send", "eph"] {
            let (id, ts, server) = (auth::random_hex::<10>(), now(), olivia.c.server_id.clone());
            let m = meta.clone().unwrap_or_default();
            let payload = match (kind, &meta) {
                ("eph", _) => auth::ephemeral_payload(&server, channel, &id, ts, 60, &m, content),
                (_, Some(m)) => auth::message_payload_v2(&server, channel, &id, ts, m, content),
                (_, None) => auth::message_payload(&server, channel, &id, ts, content),
            };
            let frame = json!({"t": kind, "channel": channel, "id": id, "ts": ts, "ttl": 60,
                "content": content, "meta": meta, "sig": olivia.c.sign(&payload)});
            let code = code_for(olivia, frame.clone()).await;
            // (Eight messages at once; then two a second.)
            tokio::time::sleep(Duration::from_millis(300)).await;
            assert_eq!(code, "bad_request", "{frame}");
        }
    }

    // An edit says where the message was written, and nowhere else.
    let id = olivia.write(&channel, "one").await.unwrap();
    settle(&mut [olivia, mia]).await;
    let m = olivia.took("message").pop().unwrap()["m"].clone();
    let Opened::Open { written, .. } = olivia.open(&m, Kind::Message, true) else {
        panic!()
    };
    let good = olivia
        .seal(&channel, What::Edit { of: written }, &id, None, "two")
        .await
        .unwrap();
    let mut elsewhere: Value = serde_json::from_str(&good.meta).unwrap();
    elsewhere["oep"] = json!(0);
    for meta in [elsewhere.to_string(), right.to_string()] {
        let sealed = Sealed {
            meta,
            content: good.content.clone(),
        };
        olivia.send_sealed("edit", &channel, &id, &sealed).await;
        assert_eq!(refusal(olivia).await["code"], "bad_request");
    }
    olivia.send_sealed("edit", &channel, &id, &good).await;
    settle(&mut [olivia, mia]).await;
    assert_eq!(mia.took("edited").len(), 1);
    assert_eq!(
        app.db
            .message_ref(m["id"].as_str().unwrap())
            .unwrap()
            .unwrap()
            .meta,
        Some(good.meta)
    );
}

/// The data directory as it lies there while the server runs: what a crash,
/// or a copy made by an operator, leaves.
fn copied(server: &TestServer) -> std::path::PathBuf {
    let to = std::env::temp_dir().join(format!("schatter-test-{}", auth::random_hex::<8>()));
    std::fs::create_dir_all(&to).unwrap();
    for name in ["schatter.db", "schatter.db-wal"] {
        std::fs::copy(server.dir.join(name), to.join(name)).unwrap();
    }
    to
}

/// These devices, with what they have on their disks, at another server.
async fn moved(server: &TestServer, devs: Vec<Dev>) -> Vec<Dev> {
    let mut out = Vec::new();
    for dev in devs {
        out.push(back(server, &dev.c.key, dev.store).await);
    }
    out
}

/// The server ends at once, in the middle of it: what it said was taken is
/// there, with the list that came with it, and everybody goes on.
#[tokio::test(flavor = "multi_thread")]
async fn a_crash_loses_no_commit() {
    let (server, app, channel, mut devs) = room_with(&[TRIAL], &["Mia", "Max"], 1).await;
    let max = devs[2].c.id.clone();
    let ids = [devs[0].c.id.clone(), devs[1].c.id.clone()];
    {
        // Max is let in, and nobody but the server has heard of it: no
        // device took its answer.
        let [olivia, _, _] = &mut devs[..] else {
            unreachable!()
        };
        let act = olivia.listing(&channel, &[&ids[0], &ids[1], &max]);
        olivia.held = Some(Vec::new());
        let out = olivia
            .machine
            .let_in(&channel, std::slice::from_ref(&max), act, now())
            .unwrap();
        olivia.done(out).await;
        let commit = commit_of(olivia, &channel).await;
        olivia.c.send(commit).await;
        for _ in 0..200 {
            if group(&app, &channel).0 == (1, 2) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
    let dir = copied(&server);
    let (second, app) = watched(Some(dir), &[TRIAL]).await;
    let everybody = set([&ids[0], &ids[1], &max]);
    assert_eq!(group(&app, &channel), ((1, 2), everybody.clone()));
    assert_eq!(app.db.mls_list(&channel).unwrap(), everybody);
    let mut devs = moved(&second, devs).await;
    let [olivia, mia, max] = &mut devs[..] else {
        unreachable!()
    };
    agree(&mut [olivia, mia, max], &channel).await;
    max.write(&channel, "got in").await.unwrap();
    settle(&mut [olivia, mia, max]).await;
    assert_eq!(mia.took("message").len(), 1);
}

/// A backup is put back: the server is behind its clients, and who was
/// removed is on its list again. Nobody writes until a keeper begins the
/// group anew, without them.
#[tokio::test(flavor = "multi_thread")]
async fn a_backup_is_put_back() {
    let (server, app, channel, mut devs) = room(&["Mia", "Max"]).await;
    let ids: Vec<String> = devs.iter().map(|d| d.c.id.clone()).collect();
    let [o, m, x] = [0, 1, 2].map(|n| ids[n].as_str());
    let backup = copied(&server);
    {
        let [olivia, mia, max] = &mut devs[..] else {
            unreachable!()
        };
        let act = olivia.listing(&channel, &[o, m]);
        let out = olivia
            .machine
            .take_out(&channel, &[x.to_owned()], act, now())
            .unwrap();
        olivia.done(out).await;
        until(&mut [olivia, mia, max], "Max is out", |_| {
            group(&app, &channel).1 == set([o, m])
        })
        .await;
        agree(&mut [olivia, mia], &channel).await;
        assert_eq!(max.status(&channel), Some(Status::Closed));
    }
    let (second, app) = watched(Some(backup), &[TRIAL]).await;
    assert_eq!(app.db.mls_list(&channel).unwrap(), set([o, m, x]));
    let mut devs = moved(&second, devs).await;
    let [olivia, mia, max] = &mut devs[..] else {
        unreachable!()
    };
    settle(&mut [olivia, mia, max]).await;
    for dev in [&mut *olivia, &mut *mia] {
        assert_eq!(
            dev.status(&channel),
            Some(Status::Broken { why: Why::SetBack })
        );
        assert!(dev.write(&channel, "into the past").await.is_err());
    }
    // Who keeps nothing cannot begin it, nor can a keeper jump ahead or go
    // back.
    let out = olivia.machine.restart(
        &channel,
        &[],
        Some(olivia.listing(&channel, &[o, m])),
        now(),
    );
    let out = out.unwrap();
    let restart = serde_json::to_value(&out.send[0]).unwrap();
    let signed = |dev: &Dev, generation: u32| {
        let mut frame = restart.clone();
        let state: State = serde_json::from_value(frame["state"].clone()).unwrap();
        let hash = schatter_mls::Founding::hash(&state).unwrap();
        let payload = schatter_proto::group_payload(&dev.c.server_id, &channel, generation, &hash);
        frame["generation"] = json!(generation);
        frame["sig"] = json!(dev.c.sign(&payload));
        frame["act"] = Value::Null;
        frame
    };
    let bent = signed(mia, 2);
    assert_eq!(code_for(mia, bent).await, "forbidden");
    for (generation, code) in [
        (0, "bad_request"),
        (1, "bad_request"),
        (1002, "bad_request"),
        (3, "mls_refused"),
    ] {
        assert_eq!(
            code_for(olivia, signed(olivia, generation)).await,
            code,
            "{generation}"
        );
    }
    assert_eq!(group(&app, &channel).0, (1, 1));
    olivia.came.clear();
    // (Their machines were told no for what they did not send.)
    (olivia.ahead, mia.ahead) = (61_000, 61_000);
    let act = olivia.listing(&channel, &[o, m]);
    let at = olivia.now();
    let out = olivia
        .machine
        .restart(&channel, &[], Some(act), at)
        .unwrap();
    olivia.done(out).await;
    until(&mut [olivia, mia, max], "begun anew", |_| {
        group(&app, &channel) == ((2, 1), set([o, m]))
    })
    .await;
    agree(&mut [olivia, mia], &channel).await;
    assert_eq!(app.db.mls_list(&channel).unwrap(), set([o, m]));
    assert!(
        mia.told
            .iter()
            .any(|e| matches!(e, Event::Restarted { by, .. } if by == o))
    );
    mia.write(&channel, "all well").await.unwrap();
    settle(&mut [olivia, mia, max]).await;
    assert_eq!(olivia.took("message").len(), 1);
    assert!(max.took("message").is_empty());
}

/// Whoever is taken off the list is sent nothing more from that moment, and
/// nobody writes until they are out of the group. A device that is asked to
/// see to it and does nothing costs ten seconds.
#[tokio::test(flavor = "multi_thread")]
async fn a_removal_holds_at_once() {
    let (server, app, channel, mut devs) = room_with(&[TRIAL], &["Mia", "Max", "Ada"], 2).await;
    let [olivia, mia, max, ada] = &mut devs[..] else {
        unreachable!()
    };
    let [o, m, x] = [&olivia.c.id, &mia.c.id, &max.c.id].map(Clone::clone);
    olivia
        .c
        .acted(json!({"k": "role", "user": ada.c.id, "role": "admin"}))
        .await;
    olivia.c.acted(json!({"k": "tables", "on": true})).await;
    settle(&mut [olivia, mia, max, ada]).await;
    let old = mia.write(&channel, "before").await.unwrap();
    settle(&mut [olivia, mia, max, ada]).await;
    max.came.clear();
    // What their machines are asked they make, and it does not go out.
    (olivia.held, mia.held) = (Some(Vec::new()), Some(Vec::new()));
    let subjects = [format!("u:{o}"), format!("u:{m}")];
    ada.c
        .acted(json!({"k": "acl_set", "channel": channel, "perm": "view", "subjects": subjects}))
        .await;
    assert_eq!(
        app.audience(&channel).unwrap(),
        set([&o, &m]).into_iter().collect()
    );
    settle(&mut [max]).await;
    assert_eq!(max.status(&channel), Some(Status::Closed));
    assert_eq!(max.took("mls_gone")[0]["act"]["user"], ada.c.id.as_str());
    for frame in reading(max, &channel, &old) {
        assert_eq!(code_for(max, frame).await, "not_found");
    }
    max.came.clear();

    // Mia has not heard of it yet, and seals under keys Max has.
    let id = mia.write(&channel, "too soon").await.unwrap();
    let error = refusal(mia).await;
    assert_eq!(
        (&error["code"], &error["ref"]),
        (&json!("mls_stale"), &json!(id))
    );
    assert_eq!(mia.took("mls_stale").len(), 1);

    // One is asked, and then the other.
    let asked = |dev: &Dev| dev.came.iter().filter(|f| f["t"] == "mls_due").count();
    let started = std::time::Instant::now();
    until(&mut [olivia, mia], "one is asked", |d| {
        asked(d[0]) + asked(d[1]) == 1
    })
    .await;
    let first = asked(olivia);
    until(&mut [olivia, mia], "both are", |d| {
        asked(d[0]) == 1 && asked(d[1]) == 1
    })
    .await;
    assert!(started.elapsed() > Duration::from_secs(8));
    let late = if first == 1 { &mut *mia } else { &mut *olivia };
    let commit = late.held.take().unwrap().pop().unwrap();
    late.ask(&commit).await;
    (olivia.held, mia.held) = (None, None);
    until(&mut [olivia, mia, max], "Max is out", |_| {
        group(&app, &channel).1 == set([&o, &m])
    })
    .await;
    agree(&mut [olivia, mia], &channel).await;
    // (Whoever lost the race waits up to two seconds.)
    while mia.write(&channel, "now").await == Err(NotSealed::Wait) {
        settle(&mut [olivia, mia, max]).await;
    }
    settle(&mut [olivia, mia, max]).await;
    assert_eq!(olivia.took("message").len(), 2);
    let heard: Vec<&Value> = max
        .came
        .iter()
        .filter(|f| f.to_string().contains(&channel))
        .collect();
    assert!(heard.is_empty(), "{heard:?}");

    // Let in again, the channel begins for them where it stands now.
    let_in(&mut [olivia, mia, max], &channel, &[&x], &[&o, &m, &x]).await;
    max.c
        .send(json!({"t": "history", "channel": channel}))
        .await;
    max.c
        .send(json!({"t": "messages_get", "channel": channel, "ids": [old]}))
        .await;
    let ready = max.took("ready").pop().unwrap();
    assert_eq!(channel_named(&ready, "secret").unwrap()["last_seq"], 0);
    settle(&mut [max]).await;
    assert_eq!(max.took("history")[0]["messages"], json!([]));
    assert_eq!(max.took("messages")[0]["gone"], json!([old]));
    // Nor is what happens to an older message told to them.
    max.came.clear();
    mia.c.delete(&channel, &old).await;
    settle(&mut [olivia, mia, max]).await;
    assert_eq!(
        (olivia.took("deleted").len(), max.took("deleted").len()),
        (1, 0)
    );
    drop(server);
}

/// A commit that does not open for the others: each says so and comes in
/// again, one at a time, and the keeper hears of it once from each.
#[tokio::test(flavor = "multi_thread")]
async fn a_commit_that_opens_for_nobody() {
    let (server, app, channel, mut devs) = room(&["Mia", "Max", "Ben"]).await;
    let [olivia, mia, max, ben] = &mut devs[..] else {
        unreachable!()
    };
    // It is due, or it would not be taken.
    let old = now() - 8 * 24 * 3_600_000;
    database(&server)
        .execute("UPDATE mls_groups SET since = ?1", [old])
        .unwrap();
    let out = mia.machine.bad_commit(&channel, |_| true, now());
    mia.done(out).await;
    until(&mut [olivia, mia, max, ben], "all are in again", |_| {
        group(&app, &channel).0 == (1, 5)
    })
    .await;
    agree(&mut [olivia, mia, max, ben], &channel).await;
    let by = |e: &Event| matches!(e, Event::Bad { by: Some(by), .. } if *by == mia.c.id);
    assert_eq!(
        olivia.told.iter().filter(|e| by(e)).count(),
        3,
        "{:?}",
        olivia.told
    );
    // Once of each, and only of a commit there was.
    let commit = app.db.mls_commit_at(
        &channel,
        schatter_mls::At {
            generation: 1,
            epoch: 1,
        },
    );
    let hash = schatter_mls::wire::hash(&commit.unwrap().unwrap());
    olivia.came.clear();
    max.came.clear();
    let bad = |epoch: u64, hash: &str| json!({"t": "mls_bad", "channel": channel, "generation": 1, "epoch": epoch, "hash": hash});
    max.c.send(bad(1, &hash)).await;
    assert_eq!(code_for(max, bad(2, &hash)).await, "not_found");
    assert_eq!(code_for(max, bad(1, &"ab".repeat(32))).await, "not_found");
    settle(&mut [olivia, mia, max, ben]).await;
    assert!(olivia.took("mls_bad").is_empty());
}

/// The state to come in by oneself is handed to one device at a time, and
/// who does nothing with it loses the turn.
#[tokio::test(flavor = "multi_thread")]
async fn one_at_a_time() {
    let (server, app, channel, mut devs) = room(&["Mia", "Max"]).await;
    let mut new = Vec::new();
    for dev in &devs[1..] {
        let mut dev = back(&server, &dev.c.key, BTreeMap::new()).await;
        dev.held = Some(Vec::new());
        new.push(dev);
    }
    let [mia, max] = &mut new[..] else {
        unreachable!()
    };
    let started = std::time::Instant::now();
    let has = |dev: &Dev| dev.held.as_ref().is_some_and(|h| !h.is_empty());
    until(&mut [mia, max], "one has it", |d| has(d[0]) || has(d[1])).await;
    assert!(!(has(mia) && has(max)));
    until(&mut [mia, max], "both had it", |d| has(d[0]) && has(d[1])).await;
    assert!(started.elapsed() > Duration::from_secs(4));
    // The first to commit is in, the other is told that it is too late, and
    // comes in after it.
    for dev in [&mut *mia, &mut *max] {
        let commit = dev.held.take().unwrap().remove(0);
        dev.ask(&commit).await;
    }
    let [olivia, one, two] = &mut devs[..] else {
        unreachable!()
    };
    agree(&mut [olivia, one, two, mia, max], &channel).await;
    assert_eq!(app.db.mls_leaves(&channel).unwrap().len(), 5);
    assert_eq!(mia.took("mls_stale").len() + max.took("mls_stale").len(), 1);
}

/// What grows has an end, and what costs has a budget.
#[tokio::test(flavor = "multi_thread")]
async fn devices_and_budgets_have_an_end() {
    let (server, app, channel, mut devs) = room(&["Mia"]).await;
    let [olivia, mia] = &mut devs[..] else {
        unreachable!()
    };
    let budgets = app.budgets(&mia.c.id);
    // Ten devices; the eleventh is refused and is in nothing.
    let db = database(&server);
    for n in 0..9 {
        db.execute(
            "INSERT INTO mls_devices VALUES (?1, ?2, 'web', 1, '', '', ?3)",
            rusqlite::params![format!("{n:064x}"), mia.c.id, now()],
        )
        .unwrap();
    }
    let mut eleventh = back(&server, &mia.c.key, BTreeMap::new()).await;
    assert_eq!(refusal(&mut eleventh).await["code"], "full");
    let frame = json!({"t": "mls_group", "channel": channel});
    assert_eq!(code_for(&mut eleventh, frame.clone()).await, "no_device");
    db.execute("DELETE FROM mls_devices WHERE sig = ''", [])
        .unwrap();

    // The same statement again changes nothing and costs nothing.
    while budgets.mls_devices.take() {}
    let device = mia.machine.device().clone();
    let (_, package) = app.db.mls_device(&device.key).unwrap().unwrap();
    let state = |package: &str| {
        json!({"t": "mls_device", "key": device.key, "kind": device.kind, "ts": device.ts,
            "sig": device.sig, "package": package})
    };
    mia.came.clear();
    mia.c.send(state(&package)).await;
    settle(&mut [mia]).await;
    assert!(mia.came.is_empty());
    assert_eq!(code_for(mia, state("AAAA")).await, "rate_limited");

    // Every other budget, used up: refused before anything is done.
    while budgets.mls_joins.take(&channel, 0) {}
    assert_eq!(code_for(mia, frame).await, "rate_limited");
    while budgets.mls_commits.take() {}
    let at = group(&app, &channel).0;
    let commit = json!({"t": "mls_commit", "channel": channel, "generation": at.0, "epoch": at.1,
        "commit": "AAAA", "info": "AAAA"});
    assert_eq!(code_for(mia, commit).await, "rate_limited");
    while budgets.mls_bad.take() {}
    let bad = json!({"t": "mls_bad", "channel": channel, "generation": 1, "epoch": 0, "hash": ""});
    assert_eq!(code_for(mia, bad).await, "rate_limited");
    while budgets.mls_devices_gone.take() {}
    let del = json!({"t": "mls_device_del", "key": device.key, "ts": now(), "sig": ""});
    assert_eq!(code_for(mia, del).await, "rate_limited");

    // Fifty such channels, and ten thousand ids.
    let more = |n: u32| {
        db.execute(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?1)
             INSERT INTO mls_groups SELECT printf('%032x', i), 1, 0, '', x'00', x'00', 0 FROM n",
            [n],
        )
        .unwrap();
    };
    more(49);
    let (_, full) = creating(olivia, "one more").await;
    assert_eq!(code_for(olivia, full.clone()).await, "bad_request");
    db.execute("DELETE FROM mls_groups WHERE since = 0", [])
        .unwrap();
    db.execute(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 9999)
         INSERT INTO mls_ids SELECT printf('%032x', i) FROM n",
        [],
    )
    .unwrap();
    assert_eq!(code_for(olivia, full.clone()).await, "bad_request");
    db.execute("DELETE FROM mls_ids WHERE id = printf('%032x', 1)", [])
        .unwrap();
    olivia.c.send(full).await;
    settle(&mut [olivia]).await;
    assert_eq!(app.db.mls_channels().unwrap().len(), 2);
}

/// Time: a device that was not here for ninety days goes, one that was away
/// for longer than the log goes back comes in anew, and keys may be renewed
/// when they are old.
#[tokio::test(flavor = "multi_thread")]
async fn what_has_had_its_time() {
    let (server, app, channel, mut devs) = room(&["Mia", "Max"]).await;
    let max = devs.pop().unwrap();
    let mia = devs.pop().unwrap();
    let olivia = &mut devs[0];
    let day = 24 * 3_600_000;
    let (key, mia_key, mia_store) = (
        max.machine.device().key.clone(),
        mia.c.key.clone(),
        mia.store.clone(),
    );
    let (max_key, max_store) = (max.c.key.clone(), max.store.clone());
    drop((max, mia));
    settle(&mut [olivia]).await;
    let db = database(&server);
    db.execute(
        "UPDATE mls_devices SET seen = ?1 WHERE key = ?2",
        rusqlite::params![now() - 91 * day, key],
    )
    .unwrap();
    app.mls_sweep(now());
    until(&mut [olivia], "Max's device goes", |_| {
        app.db.mls_leaves(&channel).unwrap().len() == 2
    })
    .await;
    agree(&mut [olivia], &channel).await;
    let due = olivia.took("mls_due");
    assert_eq!(
        (&due[0]["users"], &due[0]["devices"]),
        (&json!([]), &json!([key]))
    );

    // An old epoch is followed by one with fresh keys before anybody writes.
    db.execute("UPDATE mls_groups SET since = ?1", [now() - 8 * day])
        .unwrap();
    olivia.ahead = 8 * day;
    let at = group(&app, &channel).0;
    assert_eq!(olivia.write(&channel, "x").await, Err(NotSealed::Wait));
    until(&mut [olivia], "a new epoch", |_| {
        group(&app, &channel).0 == (at.0, at.1 + 1)
    })
    .await;
    olivia.ahead = 0;

    // The commits Mia missed are gone: she comes in by herself and is told.
    db.execute("UPDATE mls_log SET at = ?1", [now() - 91 * day])
        .unwrap();
    app.mls_sweep(now());
    let n: i64 = db
        .query_row("SELECT COUNT(*) FROM mls_log", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 0);
    let mut mia = back(&server, &mia_key, mia_store).await;
    agree(&mut [olivia, &mut mia], &channel).await;
    assert!(mia.told.contains(&Event::Missed {
        channel: channel.clone()
    }));
    // Max is on the list and has no device in it: he waits for a keeper.
    let mut max = back(&server, &max_key, max_store).await;
    settle(&mut [olivia, &mut mia, &mut max]).await;
    assert_ne!(max.status(&channel), Some(Status::Open));
    let list: Vec<String> = app.db.mls_list(&channel).unwrap().into_iter().collect();
    let list: Vec<&str> = list.iter().map(String::as_str).collect();
    let id = max.c.id.clone();
    let_in(&mut [olivia, &mut mia, &mut max], &channel, &[&id], &list).await;
}

/// Who keeps the channel is logged on the server's word, and a keeper who
/// is nobody on the server takes people out and sees the list.
#[tokio::test(flavor = "multi_thread")]
async fn keepers() {
    let (_server, app, channel, mut devs) = room(&["Mia", "Max"]).await;
    let [olivia, mia, max] = &mut devs[..] else {
        unreachable!()
    };
    let [o, m, x] = [&olivia.c.id, &mia.c.id, &max.c.id].map(Clone::clone);
    let list = json!({"t": "acl_get", "channel": channel});
    // Whoever is on the list may know it, and sets nothing by that.
    mia.c.send(list.clone()).await;
    let lists = mia.c.recv_t("acl").await["lists"].clone();
    assert_eq!(lists["view"].as_array().unwrap().len(), 3);
    let only =
        json!({"k": "acl_set", "channel": channel, "perm": "view", "subjects": [format!("u:{m}")]});
    assert_eq!(mia.c.refused(only).await, "forbidden");
    let out = olivia
        .machine
        .name_keepers(&channel, &[o.clone(), m.clone()], now())
        .unwrap();
    olivia.done(out).await;
    until(&mut [olivia, mia, max], "Mia keeps it", |_| {
        app.db
            .mls_leaves(&channel)
            .unwrap()
            .iter()
            .filter(|l| l.keeper)
            .count()
            == 2
    })
    .await;
    agree(&mut [olivia, mia, max], &channel).await;
    mia.c.send(list).await;
    assert_eq!(
        mia.c.recv_t("acl").await["lists"]["view"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    // Not the rest of what an admin sets.
    let send = json!({"k": "acl_set", "channel": channel, "perm": "send", "subjects": ["r:mod"]});
    assert_eq!(mia.c.refused(send).await, "forbidden");
    let subjects = [format!("u:{o}"), format!("u:{m}")];
    mia.c
        .act(json!({"k": "acl_set", "channel": channel, "perm": "view", "subjects": subjects}))
        .await;
    until(&mut [olivia, mia, max], "Max is out", |_| {
        group(&app, &channel).1 == set([&o, &m])
    })
    .await;

    olivia.c.send(json!({"t": "audit_get", "limit": 100})).await;
    let entries = olivia.c.recv_t("audit").await["entries"].clone();
    let of = |k: &str| -> Vec<&Value> {
        let all = entries.as_array().unwrap().iter();
        all.filter(|e| {
            e["act"]
                .as_str()
                .unwrap()
                .contains(&format!("\"k\":\"{k}\""))
        })
        .collect()
    };
    let named = of("mls_keepers");
    assert_eq!((named.len(), &named[0]["sig"]), (1, &Value::Null));
    let said: Value = serde_json::from_str(named[0]["act"].as_str().unwrap()).unwrap();
    assert_eq!(
        (&said["added"], &said["removed"]),
        (&json!([m]), &json!([]))
    );
    assert!(of("acl_set").iter().all(|e| e["sig"].is_string()) && of("channel_create").len() == 1);
    assert_eq!(x, max.c.id);
}

/// Whoever is in a channel goes by their own word and changes nothing else
/// with it; the last one cannot. Let in again, they are not shown how they
/// went.
#[tokio::test(flavor = "multi_thread")]
async fn going_by_oneself() {
    let (server, app, channel, mut devs) = room(&["Mia", "Max"]).await;
    let [olivia, mia, max] = &mut devs[..] else {
        unreachable!()
    };
    let [o, m, x] = [&olivia.c.id, &mia.c.id, &max.c.id].map(Clone::clone);
    let list = |people: &[&String]| {
        let people: Vec<String> = people.iter().map(|p| format!("u:{p}")).collect();
        json!({"k": "acl_set", "channel": channel, "perm": "view", "subjects": people})
    };
    // Somebody else, somebody else as well, and nobody.
    for people in [&[&o][..], &[&o, &x], &[&x]] {
        assert_eq!(max.c.refused(list(people)).await, "forbidden");
    }
    assert_eq!(max.c.refused(list(&[])).await, "bad_request");
    assert_eq!(group(&app, &channel).1, set([&o, &m, &x]));
    max.c.act(list(&[&o, &m])).await;
    until(&mut [olivia, mia, max], "Max went", |_| {
        group(&app, &channel).1 == set([&o, &m])
    })
    .await;
    agree(&mut [olivia, mia], &channel).await;
    assert_eq!(max.status(&channel), Some(Status::Closed));
    assert_eq!(max.took("acted").len(), 1);
    assert_eq!(max.took("mls_gone")[0]["act"]["user"], x.as_str());
    assert_eq!(max.c.refused(list(&[&o])).await, "not_found");

    // Back in, and nothing of it is said again.
    let_in(&mut [olivia, mia, max], &channel, &[&x], &[&o, &m, &x]).await;
    let mut max = back(&server, &max.c.key, max.store.clone()).await;
    agree(&mut [olivia, mia, &mut max], &channel).await;
    assert!(max.took("mls_gone").is_empty());

    // Two windows of one device, of which one has the machine: what happens
    // goes to both, and the other can ask again where the groups stand, and
    // is told that alone.
    let (mut window, _) = again(&server, &max.c.key, "Max").await;
    let hello = json!({"t": "mls_hello", "key": max.machine.device().key});
    window.send(hello.clone()).await;
    window.recv_t("mls_ready").await;
    window.send(hello).await;
    assert_eq!(window.recv().await["t"], "mls_ready");
    max.came.clear();

    // The only keeper goes too, and then the last one is the last one.
    olivia.c.act(list(&[&m, &x])).await;
    until(&mut [olivia, mia, &mut max], "Olivia went", |_| {
        group(&app, &channel).1 == set([&m, &x])
    })
    .await;
    let commit = max.took("mls_commit");
    assert_eq!(commit, [window.recv_t("mls_commit").await]);
    assert!(
        app.db
            .mls_leaves(&channel)
            .unwrap()
            .iter()
            .all(|l| !l.keeper)
    );
    mia.c.act(list(&[&x])).await;
    until(&mut [mia, &mut max], "Mia went", |_| {
        group(&app, &channel).1 == set([&x])
    })
    .await;
    max.came.clear();
    max.c.act(list(&[])).await;
    let error = refusal(&mut max).await;
    assert!(
        error["message"].as_str().unwrap().contains("the last one"),
        "{error}"
    );
    olivia
        .c
        .acted(json!({"k": "channel_delete", "id": channel}))
        .await;
}

/// A new device of somebody in twenty channels is in all of them soon.
#[tokio::test(flavor = "multi_thread")]
async fn a_new_device_in_many_channels() {
    let (server, app, _, mut devs) = room(&[]).await;
    let mut olivia = devs.pop().unwrap();
    let mut channels = app.db.mls_channels().unwrap();
    while channels.len() < 20 {
        channels.push(make(&mut olivia, "another").await);
    }
    // Somebody who did not just make them has all of their budgets left.
    drop(app);
    let dir = server.dir.clone();
    stop(&dir).await;
    let (second, _app) = watched(Some(copied(&server)), &[TRIAL]).await;
    let mut new = back(&second, &olivia.c.key, BTreeMap::new()).await;
    let started = std::time::Instant::now();
    let open = |dev: &Dev| {
        let open = |c: &&String| dev.status(c) == Some(Status::Open);
        channels.iter().filter(open).count()
    };
    while open(&new) < channels.len() {
        new.step().await;
        let out = new.machine.tick(new.now());
        new.done(out).await;
        assert!(
            started.elapsed() < Duration::from_secs(120),
            "{}",
            open(&new)
        );
    }
}

/// One's own device, taken out without a word and put in again, is a commit
/// like coming in by oneself: it has an end. What was asked for has none
/// of that.
#[tokio::test(flavor = "multi_thread")]
async fn commits_nobody_asked_for_have_an_end() {
    let (server, app, channel, mut devs) = room(&["Mia"]).await;
    let [olivia, mia] = &mut devs[..] else {
        unreachable!()
    };
    let mut second = back(&server, &mia.c.key, BTreeMap::new()).await;
    agree(&mut [olivia, mia, &mut second], &channel).await;
    let key = second.machine.device().key.clone();
    let budgets = app.budgets(&mia.c.id);
    while budgets.mls_joins.take(&channel, 0) {}

    mia.held = Some(Vec::new());
    let due = Frame::MlsDue {
        channel: channel.clone(),
        users: vec![],
        devices: vec![key.clone()],
        act: None,
    };
    let out = mia.machine.take(due, now());
    mia.done(out).await;
    let commit = commit_of(mia, &channel).await;
    let before = held(&server, &app, &channel);
    assert_eq!(code_for(mia, commit.clone()).await, "rate_limited");
    assert_eq!(held(&server, &app, &channel), before);

    // The device is taken back first: then the same commit is due.
    olivia.held = Some(Vec::new());
    let ts = now();
    let payload = schatter_proto::device_del_payload(&mia.c.server_id, &key, ts);
    let sig = mia.c.sign(&payload);
    let del = json!({"t": "mls_device_del", "key": key, "ts": ts, "sig": sig});
    mia.c.send(del).await;
    mia.c.send(commit).await;
    until(&mut [olivia, mia], "the device goes", |_| {
        app.db.mls_leaves(&channel).unwrap().len() == 2
    })
    .await;
}

/// A server was set back and went on with who was behind: its group has the
/// number another device stands at, and is another group. By its mark that
/// device sees it, and writes nothing nobody could read.
#[tokio::test(flavor = "multi_thread")]
async fn the_same_number_of_another_group() {
    let (server, app, channel, mut devs) = room(&["Mia"]).await;
    let (backup, mia_then) = (copied(&server), devs[1].store.clone());
    let names = [devs[0].c.id.clone(), devs[1].c.id.clone()];
    {
        let [olivia, mia] = &mut devs[..] else {
            unreachable!()
        };
        let out = olivia
            .machine
            .name_keepers(&channel, &names, now())
            .unwrap();
        olivia.done(out).await;
        until(&mut [olivia, mia], "a keeper more", |_| {
            group(&app, &channel).0 == (1, 2)
        })
        .await;
        agree(&mut [olivia, mia], &channel).await;
    }
    let ahead = app.db.mls_at(&channel).unwrap().unwrap();

    // Mia has not heard of it, and a new device of hers makes another 2.
    let (second, app) = watched(Some(backup), &[TRIAL]).await;
    let mut mia = back(&second, &devs[1].c.key, mia_then).await;
    let mut new = back(&second, &devs[1].c.key, BTreeMap::new()).await;
    until(&mut [&mut mia, &mut new], "another 2", |_| {
        group(&app, &channel).0 == (1, 2)
    })
    .await;
    agree(&mut [&mut mia, &mut new], &channel).await;
    let behind = app.db.mls_at(&channel).unwrap().unwrap();
    assert_eq!(ahead.0, behind.0);
    assert!(ahead.1 != behind.1 && behind.1.len() == 32);

    let olivia = devs.swap_remove(0);
    let mut olivia = back(&second, &olivia.c.key, olivia.store).await;
    settle(&mut [&mut olivia]).await;
    let heads = olivia.took("mls_ready");
    assert_eq!(heads[0]["channels"][0]["mark"], behind.1.as_str());
    assert_eq!(
        olivia.status(&channel),
        Some(Status::Broken { why: Why::Split })
    );
    assert!(olivia.write(&channel, "to nobody").await.is_err());
    // What is refused says the mark as well.
    let junk = json!({"t": "mls_commit", "channel": channel, "generation": 1, "epoch": 0,
        "commit": "AAAA", "info": "AAAA"});
    olivia.c.send(junk).await;
    assert_eq!(
        olivia.c.recv_t("mls_stale").await["mark"],
        behind.1.as_str()
    );
}
