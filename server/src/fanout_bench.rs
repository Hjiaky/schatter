//! What the turn costs as a server grows, and that the fast way of putting
//! together what everyone is sent says what the plain way says.
//!
//! `cargo test --release -p schatter-server --lib fanout -- --ignored --nocapture`
//! with `MEMBERS=300`; half are online, one in ten of those twice.

use super::*;
use crate::app::Out;
use crate::config::Config;
use clap::Parser;
use ed25519_dalek::{Signer, SigningKey};
use rusqlite::{Connection, params};
use sha2::Digest as _;
use std::collections::HashSet;
use std::time::Instant;
use tokio::sync::mpsc::UnboundedReceiver;

struct World {
    app: Arc<App>,
    dir: std::path::PathBuf,
    db: Connection,
    keys: Vec<SigningKey>,
    ids: Vec<String>,
    open: String,
    shut: String,
    rx: Vec<(Outbox, UnboundedReceiver<Out>)>,
    first: SessionId,
    _server: crate::Server,
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn hex_of(kind: &str, n: usize, len: usize) -> String {
    let mut s = hex::encode(sha2::Sha256::digest(format!("{kind}{n}")));
    s.truncate(len);
    s
}

/// 50 channels (5 of them voice), 10 with a list of who may view them, 10
/// groups, 20 000 messages, everyone's read marks, 3 conversations each.
async fn world(members: usize) -> World {
    world_with(members, false).await
}

async fn world_with(members: usize, guests: bool) -> World {
    let dir = std::env::temp_dir().join(format!("schatter-fanout-{}", auth::random_hex::<8>()));
    let server = crate::Server::bind(Config::parse_from([
        "schatter".to_owned(),
        "--listen=127.0.0.1:0".to_owned(),
        "--voice-port=0".to_owned(),
        "--voice-ip=127.0.0.1".to_owned(),
        format!("--data-dir={}", dir.display()),
        format!("--guest-mode={guests}"),
    ]))
    .await
    .unwrap();
    let app = server.app.clone();
    let mut db = Connection::open(dir.join("schatter.db")).unwrap();
    let tx = db.transaction().unwrap();
    let keys: Vec<SigningKey> = (0..members)
        .map(|n| {
            let mut seed = [7u8; 32];
            seed[..8].copy_from_slice(&(n as u64).to_le_bytes());
            SigningKey::from_bytes(&seed)
        })
        .collect();
    let ids: Vec<String> = keys
        .iter()
        .map(|k| hex::encode(k.verifying_key().to_bytes()))
        .collect();
    for g in 0..10 {
        tx.execute(
            "INSERT INTO groups (id, name, color) VALUES (?1, ?2, '#aabbcc')",
            params![hex_of("g", g, 16), format!("Group {g}")],
        )
        .unwrap();
    }
    for (n, id) in ids.iter().enumerate() {
        // 0: owner, 1: admin, 2 to 4: moderators, then one regular in five.
        let role = match n {
            0 => "owner",
            1 => "admin",
            2..=4 => "mod",
            _ if n % 5 == 0 => "regular",
            _ => "member",
        };
        let item = hex_of("i", n, 16);
        tx.execute(
            "INSERT INTO users (id, name, role, joined_at, avatar, worn, cases, join_seq)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 2, ?7)",
            params![
                id,
                format!("Member number {n}"),
                role,
                1_700_000_000_000i64 + n as i64,
                (n % 2 == 0).then(|| hex_of("a", n, 64)),
                (n % 3 == 0).then_some(&item),
                // Some before the first message, some between, some after.
                n as i64 * 400,
            ],
        )
        .unwrap();
        if n % 3 == 0 {
            tx.execute(
                "INSERT INTO items (id, user, tier, seed, heat, at) VALUES (?1, ?2, 1, 5, 6, 7)",
                params![item, id],
            )
            .unwrap();
        }
        for g in 0..n % 4 {
            tx.execute(
                "INSERT INTO group_members (grp, user) VALUES (?1, ?2)",
                params![hex_of("g", (n + g) % 10, 16), id],
            )
            .unwrap();
        }
    }
    let channels: Vec<String> = (0..50).map(|c| hex_of("c", c, 24)).collect();
    for (c, id) in channels.iter().enumerate() {
        tx.execute(
            "INSERT INTO channels (id, name, kind, position, created_at, topic)
             VALUES (?1, ?2, ?3, ?4, ?4, 'What this channel is about')",
            params![
                id,
                format!("channel-{c}"),
                if c >= 45 { "voice" } else { "text" },
                c as i64 + 10
            ],
        )
        .unwrap();
        let list = |perm: &str, subject: String| {
            tx.execute(
                "INSERT INTO channel_acl (channel, perm, subject) VALUES (?1, ?2, ?3)",
                params![id, perm, subject],
            )
            .unwrap();
        };
        match c {
            10..=13 => list("view", "r:mod".into()),
            14..=17 => {
                list("view", format!("g:{}", hex_of("g", c - 14, 16)));
                list("view", format!("u:{}", ids[7]));
            }
            18 => list("view", "r:regular".into()),
            // Guests in some of them, by role, by name and by group.
            25 => list("view", "r:member".into()),
            26 => {
                list("view", "r:member".into());
                list("attach", "r:member".into());
            }
            45 => list("view", format!("g:{}", hex_of("g", 1, 16))),
            20..=24 => list("send", "r:regular".into()),
            46 => list("speak", "r:regular".into()),
            _ => {}
        }
    }
    tx.execute(
        "INSERT INTO channel_acl (channel, perm, subject) VALUES ('', 'attach', 'r:member')",
        [],
    )
    .unwrap();
    let message = |id: String, channel: &str, author: &str, all: bool| {
        tx.execute(
            "INSERT INTO messages (id, channel_id, author, content, ts, sig, mention_all, at)
             VALUES (?1, ?2, ?3, 'A message of the usual length, more or less.', 1, 'x', ?4, 1)",
            params![id, channel, author, all],
        )
        .unwrap();
    };
    for m in 0..20_000 {
        let author = &ids[m * 7 % members];
        message(hex_of("m", m, 32), &channels[m % 45], author, m % 500 == 0);
    }
    for (n, id) in ids.iter().enumerate() {
        for (c, channel) in channels.iter().enumerate() {
            if (n + c) % 3 != 0 {
                tx.execute(
                    "INSERT INTO read_state (user, channel, seq) VALUES (?1, ?2, ?3)",
                    params![id, channel, 19_000 + (n * 13 + c) as i64 % 1000],
                )
                .unwrap();
            }
        }
        for k in 1..=3 {
            let peer = &ids[(n + k * 11) % members];
            let dm = hex_of("dm", n * 10 + k, 24);
            tx.execute(
                "INSERT INTO channels (id, name, kind, position, created_at)
                 VALUES (?1, '', 'dm', 0, 1)",
                [&dm],
            )
            .unwrap();
            for user in [id, peer] {
                tx.execute(
                    "INSERT OR IGNORE INTO dm_members (channel, user) VALUES (?1, ?2)",
                    [&dm, user],
                )
                .unwrap();
            }
            message(hex_of("d", n * 10 + k, 32), &dm, id, false);
        }
    }
    for s in 0..20 {
        tx.execute(
            "INSERT INTO sounds (id, name, role, file, pos) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                hex_of("s", s, 16),
                format!("Sound {s}"),
                if s % 4 == 0 { "mod" } else { "member" },
                hex_of("sf", s, 64),
                s as i64
            ],
        )
        .unwrap();
    }
    tx.commit().unwrap();

    let mut rx = Vec::new();
    let mut first = 0;
    for (n, id) in ids.iter().enumerate().filter(|(n, _)| n % 2 == 0 || *n < 6) {
        for device in 0..=usize::from(n % 20 == 0) {
            let (out, queue) = Outbox::new();
            let (session, _) = app.register(id, out.clone(), None).unwrap();
            if n == 6 && device == 0 {
                first = session;
            }
            // Four percent of the members sit in voice.
            if n % 50 == 0 && device == 0 {
                app.seat_in_voice(session, id, &channels[45 + n / 50 % 5]);
            }
            rx.push((out, queue));
        }
        app.file_key(id);
    }
    World {
        app,
        dir,
        db,
        keys,
        open: channels[0].clone(),
        shut: channels[14].clone(),
        ids,
        rx,
        first,
        _server: server,
    }
}

impl World {
    /// Takes what was queued for everyone; how many bytes it was.
    fn drain(&mut self) -> usize {
        let mut bytes = 0;
        for (out, rx) in &mut self.rx {
            while let Ok(Out::Frame(f)) = rx.try_recv() {
                out.written(f.len());
                bytes += f.len();
            }
        }
        bytes
    }

    fn member(&self, n: usize) -> Member {
        let mut m = self.app.db.user(&self.ids[n]).unwrap().unwrap();
        m.online = self.app.is_online(&m.id);
        m
    }

    /// A connection of member 6 (a plain member, online) with full budgets.
    fn conn(&self, n: usize) -> Conn {
        Conn {
            app: self.app.clone(),
            session: self.first,
            user: self.ids[n].clone(),
            budgets: Arc::default(),
        }
    }

    fn send(&self, n: usize, channel: &str, meta: Option<&str>) -> ClientMsg {
        let (id, ts, content) = (auth::random_hex::<16>(), db::now_ms(), "Hello there");
        let server = self.app.key.id();
        let payload = match meta {
            Some(meta) => auth::message_payload_v2(server, channel, &id, ts, meta, content),
            None => auth::message_payload(server, channel, &id, ts, content),
        };
        ClientMsg::Send {
            channel: channel.to_owned(),
            id,
            ts,
            content: content.to_owned(),
            meta: meta.map(str::to_owned),
            sig: hex::encode(self.keys[n].sign(payload.as_bytes()).to_bytes()),
        }
    }

    /// Runs `op` `times` times and prints the median, the least and the most.
    fn time(&mut self, what: &str, times: usize, mut op: impl FnMut(&World, usize)) {
        let mut took = Vec::new();
        let mut bytes = 0;
        for n in 0..times {
            let at = Instant::now();
            op(self, n);
            took.push(at.elapsed().as_secs_f64() * 1e6);
            bytes = self.drain();
        }
        took.sort_by(f64::total_cmp);
        println!(
            "{what:<44} {:>11.1} us  ({:.1} .. {:.1})  {bytes} B queued",
            took[times / 2],
            took[0],
            took[times - 1]
        );
    }
}

/// What `App::allowed` said before the lists were read once: every list
/// asked of the database, every time.
fn plain_allowed(app: &App, user: &Member, perm: Perm, channel: &str) -> bool {
    let two = app.db.dm_members(channel).unwrap();
    if !two.is_empty() {
        return two.contains(&user.id) && matches!(perm, Perm::View | Perm::Send | Perm::React);
    }
    if user.role >= Role::Admin {
        return true;
    }
    if perm != Perm::View && !plain_allowed(app, user, Perm::View, channel) {
        return false;
    }
    // The rules for guests, said a second time.
    let guest = plain_guest(app, user);
    if guest && !matches!(perm, Perm::View | Perm::Send | Perm::React | Perm::Speak) {
        return false;
    }
    let list = match guest && perm == Perm::View {
        true => app
            .db
            .acl(channel)
            .unwrap()
            .remove("view")
            .unwrap_or_default(),
        false => app.db.acl_subjects(channel, perm.as_str()).unwrap(),
    };
    if list.is_empty() {
        if guest && perm == Perm::View {
            return false;
        }
        return match perm {
            Perm::MentionEveryone | Perm::ManageMessages => user.role >= Role::Mod,
            _ => true,
        };
    }
    list.iter().any(|s| match s.split_once(':') {
        Some(("u", id)) => id == user.id,
        Some(("g", group)) => user.groups.iter().any(|g| g == group),
        Some(("r", role)) => Role::parse(role).is_some_and(|role| user.role >= role),
        _ => false,
    })
}

fn plain_guest(app: &App, user: &Member) -> bool {
    user.role == Role::Member && app.db.meta("guests").unwrap().as_deref() == Some("on")
}

/// Who may view `channel`, asked of each member in turn.
fn plain_viewers(app: &App, channel: &str) -> HashSet<String> {
    if !app.db.channel_exists(channel).unwrap() {
        return HashSet::new();
    }
    let members = app.db.users().unwrap().into_iter();
    members
        .filter(|m| plain_allowed(app, m, Perm::View, channel))
        .map(|m| m.id)
        .collect()
}

/// `ready` as it was put together before anything was shared.
fn plain_ready(app: &App, me: &Member) -> serde_json::Value {
    let guest = plain_guest(app, me);
    let floor = if guest { me.join_seq } else { 0 };
    let mut channels = app.db.channels(&me.id, floor).unwrap();
    channels.retain(|c| plain_allowed(app, me, Perm::View, &c.id));
    for c in &mut channels {
        c.can = Perm::ALL
            .into_iter()
            .filter(|perm| plain_allowed(app, me, *perm, &c.id))
            .map(Perm::as_str)
            .collect();
        let on = app.db.meta("guests").unwrap().as_deref() == Some("on");
        let list = app.db.acl_subjects(&c.id, "view").unwrap();
        c.restricted = !(list.is_empty()
            || list.contains(&"r:member".to_owned())
            || on && list.contains(&"r:regular".to_owned()));
        let own = app.db.acl(&c.id).unwrap().remove("view");
        c.guests = own.is_some_and(|own| own.contains(&"r:member".to_owned()));
    }
    let mut members = app.db.users().unwrap();
    for m in &mut members {
        m.online = app.is_online(&m.id);
    }
    let mut voice = app.voice_of_all();
    voice.retain(|s| plain_allowed(app, me, Perm::View, s.channel.as_deref().unwrap()));
    let mut sounds = app.db.sounds().unwrap();
    sounds.retain(|s| s.role <= me.role && !guest);
    let mut groups = app.db.groups().unwrap();
    groups.retain(|g| !guest || me.groups.contains(&g.id));
    let mut ready = serde_json::json!({
        "t": "ready",
        "file_key": app.file_key(&me.id),
        "me": me,
        "server": app.server_info(),
        "channels": channels,
        "members": members,
        "voice": voice,
        "prefs": app.db.notify_prefs(&me.id).unwrap(),
        "groups": groups,
        "dms": app.db.dms(&me.id).unwrap(),
        "blocked": app.db.blocked_by(&me.id).unwrap(),
        "dm_open": app.db.dm_open(&me.id).unwrap(),
        "soundboard": {"slots": sound_slots(app).unwrap(), "sounds": sounds},
        "cases": app.db.case_state(&me.id, today()).unwrap(),
    });
    if me.role >= Role::Admin {
        ready["storage"] = serde_json::json!({
            "used": app.db.storage_used().unwrap(),
            "quota": i64::try_from(app.cfg.storage_quota_gb * 1_000 * MB).unwrap(),
        });
    }
    if let Some(group) = app.cases_group().unwrap().filter(|_| !guest) {
        ready["cases_group"] = group.into();
    }
    ready
}

fn members() -> usize {
    std::env::var("MEMBERS").map_or(300, |n| n.parse().unwrap())
}

#[tokio::test]
#[ignore = "a measurement"]
async fn fanout_cost() {
    let w = &mut world(members()).await;
    let _turn = w.app.clone();
    let _turn = _turn.turn().await;
    println!("{} members, {} connections", w.ids.len(), w.rx.len());
    let (me, admin) = (w.member(6), w.member(1));
    let (open, shut) = (w.open.clone(), w.shut.clone());
    let restricted_author = (6..w.ids.len())
        .find(|n| plain_allowed(&w.app, &w.member(*n), Perm::Send, &shut))
        .unwrap();
    let big = if w.ids.len() > 1500 { 3 } else { 9 };

    w.time("user() (start of every request)", 2000, |w, _| {
        w.app.db.user(&me.id).unwrap();
    });
    w.time("allowed(Send), open channel", 2000, |w, _| {
        assert!(w.app.allowed(&me, Perm::Send, &open));
    });
    w.time("members()", 50, |w, _| {
        w.app.members().unwrap();
    });
    w.time("ready + send, plain member (a login)", 30, |w, _| {
        let all = Common::read(&w.app).unwrap();
        w.app
            .send_to(w.first, &ready_for(&w.app, &all, &me, false).unwrap().0);
    });
    w.time("ready + send, admin", 30, |w, _| {
        let all = Common::read(&w.app).unwrap();
        w.app
            .send_to(w.first, &ready_for(&w.app, &all, &admin, false).unwrap().0);
    });
    w.time("resync, one person", 30, |w, _| {
        resync(&w.app, Some(&me.id)).unwrap();
    });
    w.time("resync, everyone", big, |w, _| {
        resync(&w.app, None).unwrap();
    });
    w.time("voice_reconcile", 50, |w, _| w.app.voice_reconcile());
    w.time("frame to an open channel", 500, |w, _| {
        let id = "x".to_owned();
        let channel = open.clone();
        w.app
            .broadcast_channel(&channel.clone(), &ServerMsg::Read { channel, seq: 1 });
        drop(id);
    });
    w.time("frame to a restricted channel", 200, |w, _| {
        let channel = shut.clone();
        w.app
            .broadcast_channel(&channel.clone(), &ServerMsg::Read { channel, seq: 1 });
    });
    w.time("frame to one person", 2000, |w, _| {
        w.app.send_to_user(
            &me.id,
            &ServerMsg::Read {
                channel: open.clone(),
                seq: 1,
            },
        );
    });
    let sends: Vec<_> = (0..200).map(|_| w.send(6, &open, None)).collect();
    let mut it = sends.into_iter();
    w.time("request: message, open channel", 200, move |w, _| {
        assert!(w.conn(6).dispatch(it.next().unwrap()).is_ok());
    });
    let sends: Vec<_> = (0..200)
        .map(|_| w.send(restricted_author, &shut, None))
        .collect();
    let mut it = sends.into_iter();
    w.time("request: message, restricted channel", 200, move |w, _| {
        let sent = w.conn(restricted_author).dispatch(it.next().unwrap());
        assert!(sent.is_ok());
    });
    let here = r#"{"here":true}"#;
    let sends: Vec<_> = (0..9).map(|_| w.send(2, &open, Some(here))).collect();
    let mut it = sends.into_iter();
    w.time("request: message with @here", 9, move |w, _| {
        assert!(w.conn(2).dispatch(it.next().unwrap()).is_ok());
    });
    w.time("request: read mark", 500, |w, n| {
        let read = ClientMsg::Read {
            channel: open.clone(),
            seq: 30_000 + n as i64,
        };
        assert!(w.conn(6).dispatch(read).is_ok());
    });
    w.time("register + unregister", 500, |w, _| {
        let (out, _rx) = Outbox::new();
        let (session, _) = w.app.register(&w.ids[7], out, None).unwrap();
        w.app.unregister(session);
    });
}

#[tokio::test]
#[ignore = "a measurement"]
async fn fanout_parts() {
    let w = &mut world(members()).await;
    let me = w.member(6);
    let all = Common::read(&w.app).unwrap();
    macro_rules! part {
        ($($e:expr),* $(,)?) => {$(
            w.time(stringify!($e), 300, |w, _| { let app = &w.app; let _ = std::hint::black_box($e(app)); });
        )*};
    }
    let id = &me.id;
    part!(
        |a: &App| a.db.channels(id, 0),
        |a: &App| a.db.dms(id),
        |a: &App| a.db.notify_prefs(id),
        |a: &App| a.db.blocked_by(id),
        |a: &App| a.db.dm_open(id),
        |a: &App| a.db.case_state(id, 1),
        |a: &App| a.file_key(id),
        |a: &App| a.server_info(),
        |a: &App| a.voice_states(&me, &all.lists),
        |a: &App| a.db.lists(None),
        |a: &App| a.db.users(),
        |a: &App| a.online_users(),
        |a: &App| sound_slots(a),
        |_: &App| serde_json::value::to_raw_value(&all.members),
        |a: &App| Common::read(a),
        |a: &App| ready_for(a, &all, &me, false),
        |a: &App| a.send_to(1, &ready_for(a, &all, &me, false).unwrap().0),
    );
}

/// Everything [`ready_for`] and [`resync`] say is what the plain way says,
/// for a member of every role, after every kind of change.
#[tokio::test]
async fn ready_is_what_it_was() {
    same_as_the_plain_way(false).await;
}

/// The same in guest mode, where who sees what is said twice too.
#[tokio::test]
async fn ready_is_what_it_is_for_guests() {
    same_as_the_plain_way(true).await;
}

async fn same_as_the_plain_way(guests: bool) {
    let w = &mut world_with(60, guests).await;
    assert_eq!(w.app.guests_on(), guests);
    let _turn = w.app.clone();
    let _turn = _turn.turn().await;
    let check = |w: &mut World, what: &str| {
        let sorted = |mut v: serde_json::Value| {
            // In the order of a hash map, both of them.
            if let Some(voice) = v["voice"].as_array_mut() {
                voice.sort_by_key(|s| s["user"].to_string());
            }
            v
        };
        w.drain();
        for n in 0..w.ids.len() {
            let Some(mut me) = w.app.db.user(&w.ids[n]).unwrap() else {
                continue;
            };
            me.online = w.app.is_online(&me.id);
            let plain = sorted(plain_ready(&w.app, &me));
            let all = Common::read(&w.app).unwrap();
            let fast =
                serde_json::to_string(&ready_for(&w.app, &all, &me, false).unwrap().0).unwrap();
            assert_eq!(
                sorted(serde_json::from_str(&fast).unwrap()),
                plain,
                "{what}: ready of {n}"
            );
        }
        // What each connection is sent when everyone is told everything.
        resync(&w.app, None).unwrap();
        let app = w.app.clone();
        let mut told = 0;
        for (_, rx) in &mut w.rx {
            while let Ok(Out::Frame(f)) = rx.try_recv() {
                let v = sorted(serde_json::from_str(&f).unwrap());
                if v["t"] != "ready" {
                    continue;
                }
                let mut me = app
                    .db
                    .user(v["me"]["id"].as_str().unwrap())
                    .unwrap()
                    .unwrap();
                me.online = true;
                assert_eq!(v, sorted(plain_ready(&app, &me)), "{what}: resync");
                told += 1;
            }
        }
        assert_eq!(told, w.rx.len(), "{what}");
        let channels = w.app.db.channels(&w.ids[0], 0).unwrap();
        for id in channels.iter().map(|c| c.id.as_str()).chain(["nowhere"]) {
            let everyone = || {
                w.app
                    .db
                    .users()
                    .unwrap()
                    .into_iter()
                    .map(|m| m.id)
                    .collect()
            };
            let who: HashSet<String> = w.app.audience(id).unwrap_or_else(everyone);
            assert_eq!(who, plain_viewers(&w.app, id), "{what}: who sees {id}");
            for user in w.app.db.users().unwrap() {
                for perm in Perm::ALL {
                    assert_eq!(
                        w.app.allowed(&user, perm, id),
                        plain_allowed(&w.app, &user, perm, id),
                        "{what}: {perm:?} in {id}"
                    );
                }
            }
        }
    };
    check(w, "as seeded");
    let (shut, open) = (w.shut.clone(), w.open.clone());
    for (what, sql) in [
        (
            "a role",
            format!("UPDATE users SET role = 'mod' WHERE id = '{}'", w.ids[8]),
        ),
        (
            "a list goes",
            format!("DELETE FROM channel_acl WHERE channel = '{shut}'"),
        ),
        (
            "a list comes",
            format!("INSERT INTO channel_acl VALUES ('{open}', 'view', 'r:regular')"),
        ),
        (
            "nobody but admins",
            format!("INSERT INTO channel_acl VALUES ('{shut}', 'view', 'r:admin')"),
        ),
        (
            "a default for all channels",
            "INSERT INTO channel_acl VALUES ('', 'view', 'r:regular')".into(),
        ),
        (
            "a default that names everyone, which lets no guest in",
            "UPDATE channel_acl SET subject = 'r:member' WHERE channel = '' AND perm = 'view'"
                .into(),
        ),
        (
            "a subject that is none",
            format!("UPDATE channel_acl SET subject = 'r:king' WHERE channel = '{shut}'"),
        ),
        (
            "a group empties",
            format!(
                "DELETE FROM group_members WHERE grp = '{}'",
                hex_of("g", 1, 16)
            ),
        ),
        (
            "someone goes",
            format!("UPDATE users SET status = 'left' WHERE id = '{}'", w.ids[9]),
        ),
        (
            "a group for cases",
            format!(
                "INSERT INTO meta VALUES ('{}', '{}')",
                crate::cases::GROUP_SETTING,
                hex_of("g", 2, 16)
            ),
        ),
    ] {
        w.db.execute(&sql, []).unwrap();
        check(w, what);
    }
}
