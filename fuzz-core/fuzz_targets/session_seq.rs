//! A whole `Session` against a server that is a script: an honest
//! handshake, a `ready` the fuzzer fills, the tables the client asks for,
//! then a sequence of frames of every kind the session itself checks
//! (tables, table data, cases, pokes, ephemeral messages, signed and
//! forged messages and reactions, `ready` again), then the end of the
//! connection. Every event that comes out is held to what the architecture
//! document says is passed on, and applied to a `State` that is checked as
//! in `state_seq`. The session has to end, and soon.
#![no_main]

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;
use std::time::Duration;

use arbitrary::Arbitrary;
use base64::Engine as _;
use futures_util::{SinkExt, StreamExt};
use libfuzzer_sys::fuzz_target;
use schatter_core::wire::{Frame, Item, MAX_ITEMS, MAX_TABLE_DATA, MAX_TABLE_USERS};
use schatter_core::{Closed, Event, Identity, Options, Session, State, verify};
use schatter_fuzz_core::{check_state, person, server_key, violated};
use schatter_proto as proto;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message as WsMessage;

#[derive(Arbitrary, Debug, Clone)]
struct ItemSpec {
    id: u8,
    bad_id: bool,
    tier: u8,
    heat: u16,
}

impl ItemSpec {
    fn id(&self) -> String {
        if self.bad_id {
            match self.id % 4 {
                0 => String::new(),
                1 => "x".repeat(65 + usize::from(self.id)),
                2 => format!("not-{}", self.id),
                _ => format!("{:016x}é", self.id),
            }
        } else {
            format!("{:016x}", self.id)
        }
    }
    fn json(&self) -> Value {
        json!({"id": self.id(), "tier": self.tier % 8, "seed": 1, "heat": self.heat % 1200})
    }
}

#[derive(Arbitrary, Debug, Clone)]
enum Spec {
    Table {
        id: u8,
        users: Vec<u8>,
    },
    TableData {
        id: u8,
        from: u8,
        data: Vec<u8>,
        raw: Option<String>,
        big: bool,
    },
    Cases {
        n: u32,
        gained: Option<u32>,
        by: u8,
        add: Option<ItemSpec>,
        drop: Option<u8>,
        worn: Option<u8>,
    },
    ManyAdds(u16),
    CaseOpened(ItemSpec),
    Poke {
        from: u8,
        to_other: bool,
        text: String,
        forged: bool,
    },
    Press {
        from: u8,
        button: String,
        id: u8,
        age_s: i32,
        forged: bool,
    },
    Eph {
        author: u8,
        ttl: u32,
        age_s: i32,
        meta: Option<String>,
        forged: bool,
    },
    Message {
        ch: u8,
        author: u8,
        content: String,
        forged: bool,
    },
    Reaction {
        user: u8,
        emoji: String,
        on: bool,
        forged: bool,
    },
    Ready {
        other_server: bool,
        other_me: bool,
        items: Vec<ItemSpec>,
        worn: Option<u8>,
    },
    Member {
        card: Option<String>,
        tier: u8,
        heat: u16,
    },
    Garbage(u8),
    Raw(String),
}

#[derive(Arbitrary, Debug)]
struct Input {
    items: Vec<ItemSpec>,
    worn: Option<u8>,
    joins: Vec<u8>,
    frames: Vec<Spec>,
}

fn table_id(n: u8) -> String {
    format!("table{:012}", n % 20)
}

fn user(n: u8, me: &str) -> String {
    match n % 12 {
        0 => me.to_owned(),
        1..=8 => person(n % 12 - 1).id().to_owned(),
        9 => "not a key".into(),
        10 => "AB".repeat(32),
        _ => format!("{n:064x}"),
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn ready_json(me: &str, server: &str, items: &[ItemSpec], worn: Option<u8>) -> Value {
    let mut ready = json!({"t": "ready",
        "me": {"id": me, "name": "x", "role": "member", "online": true},
        "server": {"id": server, "name": "S"},
        "channels": [{"id": "c0", "name": "n", "kind": "text"}, {"id": "c1", "name": "n", "kind": "text"}],
        "members": [], "voice": []});
    if !items.is_empty() || worn.is_some() {
        ready["cases"] = json!({"n": 1, "items": items.iter().map(ItemSpec::json).collect::<Vec<_>>(),
            "worn": worn.map(|w| format!("{w:016x}"))});
    }
    ready
}

fn frame(spec: &Spec, me: &str, server: &str) -> Vec<String> {
    let sign = |who: &Identity, payload: &str, forged: bool| {
        if forged {
            person(7).sign(payload)
        } else {
            who.sign(payload)
        }
    };
    let one = |v: Value| vec![v.to_string()];
    match spec {
        Spec::Table { id, users } => one(json!({"t": "table", "id": table_id(*id), "channel": "c0",
            "users": users.iter().take(40).map(|u| user(*u, me)).collect::<Vec<_>>()})),
        Spec::TableData { id, from, data, raw, big } => {
            let data = match (raw, big) {
                (_, true) => "A".repeat(MAX_TABLE_DATA.div_ceil(3) * 4 + 4),
                (Some(raw), _) => raw.clone(),
                (None, _) => base64::engine::general_purpose::STANDARD.encode(data),
            };
            one(json!({"t": "table_data", "id": table_id(*id), "from": user(*from, me), "data": data}))
        }
        Spec::Cases { n, gained, by, add, drop, worn } => {
            let mut v = json!({"t": "cases", "cases": {"n": n, "worn": worn.map(|w| format!("{w:016x}"))}});
            if let Some(g) = gained {
                v["gained"] = json!(g);
            }
            match by % 4 {
                0 => {}
                1 => v["by"] = json!("time"),
                2 => v["by"] = json!("gift"),
                _ => v["by"] = json!("theft"),
            }
            if let Some(add) = add {
                v["add"] = add.json();
            }
            if let Some(d) = drop {
                v["drop"] = json!(format!("{d:016x}"));
            }
            one(v)
        }
        Spec::ManyAdds(n) => (0..*n % 1500)
            .map(|i| json!({"t": "cases", "cases": {"n": 1},
                "add": {"id": format!("{:016x}", 1000 + u32::from(i)), "tier": 0, "seed": 0, "heat": 0}}).to_string())
            .collect(),
        Spec::CaseOpened(item) => one(json!({"t": "case_opened", "item": item.json()})),
        Spec::Poke { from, to_other, text, forged } => {
            let who = person(*from);
            let to = if *to_other { person(6).id() } else { me };
            let id = "pok0000000000000001";
            let ts = now_ms();
            let sig = sign(who, &proto::poke_payload(server, to, id, ts, text), *forged);
            one(json!({"t": "poke", "from": who.id(), "id": id, "ts": ts, "text": text, "sig": sig}))
        }
        Spec::Press { from, button, id, age_s, forged } => {
            let who = person(*from);
            let id = format!("prs{id:016}");
            let ts = now_ms() - i64::from(*age_s) * 1000;
            let msg = "msg0000000000000001";
            let sig = sign(who, &proto::press_payload(server, "c1", msg, button, &id, ts), *forged);
            one(json!({"t": "press", "channel": "c1", "msg": msg, "button": button, "id": id,
                       "ts": ts, "from": who.id(), "sig": sig}))
        }
        Spec::Eph { author, ttl, age_s, meta, forged } => {
            let who = person(*author);
            let ts = now_ms() - i64::from(*age_s) * 1000;
            let id = "eph0000000000000001";
            let sig = sign(
                who,
                &proto::ephemeral_payload(server, "c0", id, ts, *ttl, meta.as_deref().unwrap_or(""), "hi"),
                *forged,
            );
            let mut e = json!({"id": id, "channel": "c0", "author": who.id(), "ts": ts, "ttl": ttl,
                "content": "hi", "sig": sig});
            if let Some(meta) = meta {
                e["meta"] = json!(meta);
            }
            one(json!({"t": "eph", "e": e}))
        }
        Spec::Message { ch, author, content, forged } => {
            let who = person(*author);
            let channel = format!("c{}", ch % 3);
            let id = format!("msg{:017}", ch);
            let sig = sign(who, &proto::message_payload(server, &channel, &id, 5, content), *forged);
            one(json!({"t": "message", "m": {"seq": 1, "id": id, "channel": channel,
                "author": who.id(), "content": content, "ts": 5, "at": 5, "sig": sig}}))
        }
        Spec::Reaction { user: u, emoji, on, forged } => {
            let who = person(*u);
            let id = "msg00000000000000000";
            let sig = sign(who, &proto::react_payload(server, "c0", id, 5, *on, emoji), *forged);
            one(json!({"t": "reaction", "channel": "c0", "id": id, "user": who.id(), "emoji": emoji,
                "on": on, "ts": 5, "sig": sig}))
        }
        Spec::Ready { other_server, other_me, items, worn } => {
            let s = if *other_server { person(7).id() } else { server };
            let m = if *other_me { person(6).id() } else { me };
            one(ready_json(m, s, items, *worn))
        }
        Spec::Member { card, tier, heat } => one(json!({"t": "member", "member": {
            "id": person(1).id(), "name": "n", "role": "member", "card": card,
            "skin": {"tier": tier, "seed": 0, "heat": heat}}})),
        Spec::Garbage(n) => (0..*n % 100).map(|_| "{not json".to_owned()).collect(),
        Spec::Raw(text) => vec![text.clone()],
    }
}

fn runtime() -> &'static tokio::runtime::Runtime {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap()
    })
}

fn me() -> &'static Identity {
    static ME: OnceLock<Identity> = OnceLock::new();
    ME.get_or_init(|| Identity::from_secret([0x42; 32], "me"))
}

type Ws = tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>;

async fn next_text(ws: &mut Ws) -> Option<Value> {
    loop {
        match ws.next().await {
            Some(Ok(WsMessage::Text(t))) => return serde_json::from_str::<Value>(t.as_str()).ok(),
            Some(Ok(_)) => {}
            _ => return None,
        }
    }
}

async fn run(input: Input) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let me_id = me().id().to_owned();
    let server_id = server_key().id().to_owned();
    let joins: Vec<String> = input.joins.iter().take(24).map(|j| table_id(*j)).collect();
    let frames: Vec<String> = input
        .frames
        .iter()
        .take(48)
        .flat_map(|s| frame(s, &me_id, &server_id))
        .collect();
    let sent_frames = frames.len();
    let ready = ready_json(&me_id, &server_id, &input.items, input.worn).to_string();
    let n_joins = joins.len();
    let script = tokio::spawn(async move {
        let Ok((stream, _)) = listener.accept().await else { return };
        let Ok(mut ws) = tokio_tungstenite::accept_async(stream).await else { return };
        let Some(hello) = next_text(&mut ws).await else { return };
        let nonce = "ab".repeat(32);
        let proof = proto::server_proof_payload(hello["nonce"].as_str().unwrap_or(""), &nonce);
        let challenge = json!({"t": "challenge", "v": 1, "server": {"id": server_key().id(), "name": "S"},
            "nonce": nonce, "sig": server_key().sign(&proof)});
        let _ = ws.send(WsMessage::Text(challenge.to_string().into())).await;
        let Some(_auth) = next_text(&mut ws).await else { return };
        let _ = ws.send(WsMessage::Text(ready.into())).await;
        // The tables the client asks to join, before anything about them.
        let mut heard = 0;
        while heard < n_joins {
            match next_text(&mut ws).await {
                Some(v) if v["t"] == "table_join" => heard += 1,
                Some(_) => {}
                None => return,
            }
        }
        for f in frames {
            if ws.send(WsMessage::Text(f.into())).await.is_err() {
                return;
            }
        }
        let _ = ws.close(None).await;
    });

    let mut options = Options::new(&format!("http://{addr}"));
    options.timeouts.connect = Duration::from_secs(2);
    options.timeouts.handshake = Duration::from_secs(2);
    options.timeouts.idle = Duration::from_secs(3);
    let (mut session, ready) = match Session::connect(me(), &options).await {
        Ok(s) => s,
        Err(e) => {
            // The handshake is honest; only a `ready` the fuzzer filled can
            // be refused, and only as unreadable.
            script.abort();
            let text = e.to_string();
            if text.len() > 600 {
                violated("session_error_long", || format!("an error of {} bytes", text.len()));
            }
            return;
        }
    };
    if ready.cases.as_ref().is_some_and(|c| !c.sound()) {
        violated("ready_cases_mended", || "unsound cases passed on in the first ready".into());
    }
    // The shelf as what is passed on says it is.
    let mut presses_seen: HashSet<(String, String)> = HashSet::new();
    let mut shelf: HashSet<String> = ready
        .cases
        .as_ref()
        .map(|c| c.items.iter().map(|i| i.id.clone()).collect())
        .unwrap_or_default();
    let mut state = State::new(ready);
    let mut joined: HashMap<String, Vec<String>> = HashMap::new();
    for id in &joins {
        if session.table_join(id, "c0").await.is_err() {
            return;
        }
        if joined.len() < 16 || joined.contains_key(id) {
            joined.entry(id.clone()).or_default();
        }
    }
    let mut events = 0usize;
    let ids = ["c0".to_owned(), "c1".to_owned(), "c2".to_owned()];
    loop {
        let event = tokio::time::timeout(Duration::from_secs(10), session.next()).await;
        let Ok(event) = event else {
            violated("session_hang", || "no event for 10 s after the server closed".into());
            return;
        };
        let Some(event) = event else {
            violated("session_no_closed", || "events ended without Closed".into());
            return;
        };
        events += 1;
        match event {
            Event::Closed(Closed::Silent) => {
                violated("session_silent", || "a closed connection was taken for silence".into());
                break;
            }
            Event::Closed(_) => break,
            Event::Forged { user, .. } => {
                if user.len() > 70 {
                    violated("forged_user_long", || format!("{} bytes of user", user.len()));
                }
            }
            Event::Unreadable(why) => {
                if why.len() > 210 {
                    violated("unreadable_long", || format!("{} bytes of reason", why.len()));
                }
            }
            Event::Frame(frame) => {
                match &frame {
                    Frame::Table { id, users, .. } => {
                        let Some(seats) = joined.get_mut(id) else {
                            violated("table_unjoined", || format!("table {id} not joined"));
                            continue;
                        };
                        let unique: HashSet<_> = users.iter().collect();
                        if users.len() > MAX_TABLE_USERS
                            || unique.len() != users.len()
                            || users.iter().any(|u| !proto::is_hex(u, 64))
                        {
                            violated("table_unsound", || format!("table passed on: {users:?}"));
                        }
                        if users.is_empty() {
                            joined.remove(id);
                        } else {
                            seats.clone_from(users);
                        }
                    }
                    Frame::TableData { id, from, bytes, .. } => {
                        let seated = joined.get(id).is_some_and(|s| s.contains(from));
                        if !seated {
                            violated("table_data_unseated", || format!("data from {from} at {id}"));
                        }
                        if bytes.is_empty() || bytes.len() > MAX_TABLE_DATA {
                            violated("table_data_size", || format!("{} bytes", bytes.len()));
                        }
                    }
                    Frame::Cases { cases, add, drop, gained, by } => {
                        if !matches!(by.as_deref(), None | Some("time" | "gift"))
                            || gained.is_some_and(|g| g > cases.n)
                        {
                            violated("cases_unsound", || format!("by {by:?}, gained {gained:?}"));
                        }
                        if let Some(d) = drop {
                            if !shelf.remove(d) {
                                violated("cases_drop_unheld", || format!("drop of {d}"));
                            }
                        }
                        if let Some(item) = add {
                            if !item.sound() || !shelf.insert(item.id.clone()) {
                                violated("cases_add", || format!("add of {item:?}"));
                            }
                        }
                        if shelf.len() > MAX_ITEMS {
                            violated("cases_bound", || format!("{} items held", shelf.len()));
                        }
                        if cases.worn.as_ref().is_some_and(|w| !shelf.contains(w)) {
                            violated("cases_worn", || "worn item not held".into());
                        }
                    }
                    Frame::CaseOpened { item } => {
                        if !Item::sound(item) {
                            violated("case_opened_unsound", || format!("{item:?}"));
                        }
                    }
                    Frame::Poke { from, id, ts, text, sig } => {
                        if !verify::poke(&server_id, &me_id, from, id, *ts, text, sig) {
                            violated("poke_forged", || "a forged poke passed on".into());
                        }
                        if text.chars().count() > schatter_core::wire::MAX_POKE_TEXT
                            || text.chars().any(char::is_control)
                        {
                            violated("poke_text", || format!("poke text {text:?}"));
                        }
                    }
                    Frame::Press { channel, msg, button, id, ts, from, sig } => {
                        if !verify::press(&server_id, channel, msg, button, id, *ts, from, sig) {
                            violated("press_forged", || "a forged press passed on".into());
                        }
                        // The session checked it a moment ago; a few seconds of slack.
                        if ts.abs_diff(now_ms()) > (schatter_proto::PRESS_SLACK_MS + 5_000).unsigned_abs() {
                            violated("press_stale", || format!("a press of {ts} passed on"));
                        }
                        if !presses_seen.insert((from.clone(), id.clone())) {
                            violated("press_twice", || format!("the press {id} passed on twice"));
                        }
                    }
                    Frame::Eph { e } => {
                        if !verify::ephemeral(&server_id, e) {
                            violated("eph_forged", || "a forged ephemeral passed on".into());
                        }
                        if !schatter_core::ephemeral::fresh(e, now_ms()) {
                            violated("eph_stale", || "a stale ephemeral passed on".into());
                        }
                    }
                    Frame::Message { m } => {
                        if m.verified != verify::message(&server_id, m) {
                            violated("message_verified", || "verified flag wrong".into());
                        }
                    }
                    Frame::Reaction { channel, id, user, emoji, on, ts, sig } => {
                        if !verify::reaction(&server_id, channel, id, user, emoji, *on, *ts, sig) {
                            violated("reaction_forged", || "a forged reaction passed on".into());
                        }
                    }
                    Frame::Ready(r) => {
                        if r.server.id != server_id || r.me.id != me_id {
                            violated("ready_other", || "a ready for another passed on".into());
                        }
                        if r.cases.as_ref().is_some_and(|c| !c.sound()) {
                            violated("ready_cases_mended", || "unsound cases in a later ready".into());
                        }
                        shelf = r
                            .cases
                            .as_ref()
                            .map(|c| c.items.iter().map(|i| i.id.clone()).collect())
                            .unwrap_or_default();
                    }
                    Frame::Member { member } => {
                        if member.skin.is_some_and(|s| !s.sound())
                            || member.card.as_deref().is_some_and(|c| !proto::is_hex(c, 64))
                        {
                            violated("member_mended", || format!("{member:?}"));
                        }
                    }
                    _ => {}
                }
                state.apply(&frame);
                check_state(&state, ids.iter());
            }
        }
    }
    // At most one event per frame, and the end.
    if events > sent_frames + 1 {
        violated("session_amplified", || format!("{events} events of {sent_frames} frames"));
    }
    let _ = script.await;
}

fuzz_target!(|input: Input| {
    let rt = runtime();
    rt.block_on(async {
        if tokio::time::timeout(Duration::from_secs(30), run(input)).await.is_err() {
            violated("session_hang", || "a session that did not end in 30 s".into());
        }
    });
});
