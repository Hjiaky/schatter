//! Hostile clients against a running Schatter server (review 24).
//!
//! Every scenario starts its own server (`target/release/schatter`, or
//! `$SCHATTER_BIN`) with a fresh data directory and the server's default
//! limits, on 127.0.0.1. The honest member connects from 127.0.0.1, every
//! attacking member from an address of its own in 127.1.0.0/16, so that
//! the limits per address apply as they would on the internet.
//!
//!     attack <out-dir> budgets
//!     attack <out-dir> noop
//!     attack <out-dir> pressure <idle|history|write|upload|slowread|churn|idleconn> <members> <seconds>
//!     attack <out-dir> malformed
//!     attack <out-dir> tls
//!     attack <out-dir> voice <minutes>
//!
//! Results are printed and appended to `<out-dir>/results.jsonl`.

mod client;
mod probe;
mod srv;
mod voice;

use std::collections::BTreeMap;
use std::io::Write;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use sha2::Digest;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::frame::Frame;
use tokio_tungstenite::tungstenite::protocol::frame::coding::{Data, OpCode};

use client::{Client, Identity, World, attacker_ip, new_id, random_hex};
use probe::Probe;
use srv::{Monitor, Srv};

const LOCAL: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
const OFFER: &str = include_str!("../../server/tests/fixtures/chrome_offer.sdp");

fn record(out: &Path, v: Value) {
    println!("{}", serde_json::to_string_pretty(&v).unwrap());
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(out.join("results.jsonl"))
    {
        let _ = writeln!(f, "{v}");
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let out = PathBuf::from(
        args.get(1)
            .context("usage: attack <out-dir> <scenario> ...")?,
    );
    std::fs::create_dir_all(&out)?;
    let scenario = args.get(2).map(String::as_str).unwrap_or("");
    let arg = |i: usize, d: &str| args.get(i).cloned().unwrap_or_else(|| d.to_owned());
    match scenario {
        "budgets" => budgets(&out).await,
        "noop" => noop(&out).await,
        "pressure" => {
            pressure(
                &out,
                &arg(3, "idle"),
                arg(4, "10").parse()?,
                arg(5, "30").parse()?,
            )
            .await
        }
        "malformed" => malformed(&out).await,
        "tls" => tls(&out).await,
        "voice" => voice_churn(&out, arg(3, "20").parse()?).await,
        _ => {
            eprintln!("unknown scenario {scenario:?}");
            std::process::exit(2)
        }
    }
}

// ---------------------------------------------------------------------------
// 1. Budgets across reconnects

/// One budgeted request: its name in `budget.rs`, capacity and refill per
/// second, and how to make the i-th request of it.
struct Spec {
    name: &'static str,
    cap: f64,
    rate: f64,
    make: Box<dyn Fn(&Client, usize, &Ctx) -> Value + Send + Sync>,
}

struct Ctx {
    general: String,
    lounge: String,
    target_msg: String,
    poke_to: String,
    others: Vec<String>,
    dm_offset: AtomicU64,
}

fn specs() -> Vec<Spec> {
    vec![
        Spec {
            name: "messages",
            cap: 8.0,
            rate: 2.0,
            make: Box::new(|c, i, x| c.msg(&x.general, &format!("budget {i}")).1),
        },
        Spec {
            name: "reactions",
            cap: 20.0,
            rate: 2.0,
            make: Box::new(|c, i, x| c.react(&x.general, &x.target_msg, "👍", i % 2 == 0)),
        },
        Spec {
            name: "profile",
            cap: 3.0,
            rate: 0.2,
            make: Box::new(|_, i, _| json!({"t": "set_name", "name": format!("Budget{i}")})),
        },
        Spec {
            name: "prefs",
            cap: 30.0,
            rate: 1.0,
            make: Box::new(|_, i, _| {
                json!({"t": "notify_set", "scope": "server",
                       "level": (["all", "mentions", "none"])[i % 3]})
            }),
        },
        Spec {
            name: "reads",
            cap: 20.0,
            rate: 8.0,
            make: Box::new(|_, _, x| json!({"t": "history", "channel": x.general, "limit": 50})),
        },
        Spec {
            name: "pokes",
            cap: 3.0,
            rate: 0.05,
            make: Box::new(|c, _, x| c.poke(&x.poke_to)),
        },
        Spec {
            name: "presses",
            cap: 10.0,
            rate: 1.0,
            // A message of no bot: refused, and the attempt costs a press all the same.
            make: Box::new(|c, _, x| c.press(&x.general, &x.target_msg, "retry")),
        },
        Spec {
            name: "new_dms",
            cap: 5.0,
            rate: 1.0 / 120.0,
            make: Box::new(|_, _, x| {
                let n = x.dm_offset.fetch_add(1, Ordering::Relaxed) as usize;
                json!({"t": "dm_open", "user": x.others[n % x.others.len()]})
            }),
        },
        Spec {
            name: "voice",
            cap: 10.0,
            rate: 0.1,
            make: Box::new(|_, _, x| json!({"t": "voice_join", "channel": x.lounge, "sdp": OFFER})),
        },
        Spec {
            name: "actions",
            cap: 30.0,
            rate: 1.0,
            make: Box::new(|c, _, _| {
                c.act(&json!({"k": "invite_revoke", "code": "nothing0000000000"}))
            }),
        },
        Spec {
            name: "tables",
            cap: 20.0,
            rate: 10.0,
            make: Box::new(|_, i, x| {
                if i % 2 == 0 {
                    json!({"t": "table_join", "id": "tablebudget00000", "channel": x.general})
                } else {
                    json!({"t": "table_leave", "id": "tablebudget00000"})
                }
            }),
        },
        Spec {
            name: "cases",
            cap: 20.0,
            rate: 0.5,
            make: Box::new(|_, _, _| json!({"t": "case_wear", "id": null})),
        },
        Spec {
            name: "uploads",
            cap: 60.0,
            rate: 2.0,
            make: Box::new(|_, _, x| {
                json!({"t": "file_begin", "id": new_id(), "channel": x.general, "size": 1000,
                       "sha256": random_hex(32)})
            }),
        },
    ]
}

/// Sends `reqs` and counts what is refused for the budget within `wait`.
async fn fire(c: &mut Client, reqs: Vec<Value>, wait: Duration) -> (usize, usize, Vec<String>) {
    for r in &reqs {
        let _ = c.send(r).await;
    }
    let frames = c.drain(wait).await;
    let mut limited = 0;
    let mut other = Vec::new();
    for f in frames {
        if f["t"] == "error" {
            if f["code"] == "rate_limited" {
                limited += 1;
            } else {
                other.push(format!("{}: {}", f["code"], f["message"]));
            }
        }
    }
    (reqs.len(), limited, other)
}

async fn budgets(out: &Path) -> Result<()> {
    let srv = Srv::start(out, "budgets", &[]).await?;
    let mut world = World::new(srv.addr, &srv.claim).await?;
    let general = world.general.clone();
    // Tables are off unless the owner turns them on.
    let on = world.owner.act(&json!({"k": "tables", "on": true}));
    world.owner.send(&on).await?;
    world.owner.drain(Duration::from_millis(300)).await;
    // A message to react to, a member to poke, people to open conversations with.
    let (target_msg, v) = world.owner.msg(&general, "react to me");
    world.owner.send(&v).await?;
    let (poke_id, mut poke_conn) = world.member("Pokee", attacker_ip(900)).await?;
    let mut others = Vec::new();
    for i in 0..60 {
        let (id, c) = world
            .member(&format!("Other{i}"), attacker_ip(1000 + i))
            .await?;
        others.push(id.id);
        c.close().await;
    }
    let ctx = Arc::new(Ctx {
        general: general.clone(),
        lounge: world.lounge.clone(),
        target_msg,
        poke_to: poke_id.id.clone(),
        others,
        dm_offset: AtomicU64::new(0),
    });
    // Whoever is poked reads, so their connection stays.
    tokio::spawn(async move {
        loop {
            if poke_conn.recv(Duration::from_secs(3600)).await.is_err() {
                break;
            }
        }
    });

    let mut ipn = 0;
    let mut next_ip = || {
        ipn += 1;
        attacker_ip(ipn)
    };
    let mut rows = Vec::new();
    for spec in specs() {
        let cap = spec.cap as usize;
        // (a) Use the budget up on one connection, then reconnect five
        // times and ask once each time.
        {
            let (_, mut c) = world.member(&format!("{}A", spec.name), next_ip()).await?;
            let me = c.me.clone();
            let reqs: Vec<Value> = (0..cap + 3).map(|i| (spec.make)(&c, i, &ctx)).collect();
            let t0 = Instant::now();
            let (sent1, limited1, other1) = fire(&mut c, reqs, Duration::from_millis(800)).await;
            c.close().await;
            let mut after_sent = 0;
            let mut after_limited = 0;
            let mut other2 = Vec::new();
            let t1 = Instant::now();
            for i in 0..5 {
                let mut c = Client::login(srv.addr, &me, None, None).await?;
                let r = (spec.make)(&c, cap + 3 + i, &ctx);
                let (s, l, o) = fire(&mut c, vec![r], Duration::from_millis(400)).await;
                after_sent += s;
                after_limited += l;
                other2.extend(o);
                c.close().await;
            }
            let t_after = t1.elapsed().as_secs_f64();
            let allowed_after =
                (spec.rate * (t_after + t1.duration_since(t0).as_secs_f64())).floor() as usize + 1;
            let accepted_after = after_sent - after_limited;
            let row = json!({
                "scenario": "budgets", "budget": spec.name, "mode": "exhaust_then_reconnect",
                "cap": spec.cap, "per_s": spec.rate,
                "first_conn": {"sent": sent1, "rate_limited": limited1, "other_errors": other1},
                "after_reconnect": {"sent": after_sent, "accepted": accepted_after,
                                    "allowed_by_refill": allowed_after, "secs": t_after,
                                    "other_errors": other2},
                "refilled_early": accepted_after > allowed_after,
            });
            record(out, row.clone());
            rows.push(row);
        }
        // (b) Eight connections at once, each asking for the whole budget.
        {
            let (_, c0) = world.member(&format!("{}B", spec.name), next_ip()).await?;
            let me = c0.me.clone();
            let mut conns = vec![c0];
            for _ in 0..7 {
                conns.push(Client::login(srv.addr, &me, None, None).await?);
            }
            let t0 = Instant::now();
            let mut tasks = Vec::new();
            for mut c in conns {
                let ctx = ctx.clone();
                let make = &spec.make;
                let reqs: Vec<Value> = (0..cap).map(|i| make(&c, i, &ctx)).collect();
                // Every frame counts against `requests` (60, then 30 a
                // second, shared by the eight): wait until all are answered.
                let wait = Duration::from_secs_f64(8.0 * cap as f64 / 30.0 + 2.0);
                tasks.push(tokio::spawn(async move {
                    let r = fire(&mut c, reqs, wait).await;
                    c.close().await;
                    r
                }));
            }
            let (mut sent, mut limited, mut other) = (0, 0, Vec::new());
            for t in tasks {
                let (s, l, o) = t.await?;
                sent += s;
                limited += l;
                other.extend(o);
            }
            let secs = t0.elapsed().as_secs_f64();
            let allowed = (spec.cap + spec.rate * secs).floor() as usize;
            let accepted = sent - limited;
            other.sort();
            other.dedup();
            let row = json!({
                "scenario": "budgets", "budget": spec.name, "mode": "eight_parallel",
                "cap": spec.cap, "per_s": spec.rate, "sent": sent, "accepted": accepted,
                "allowed": allowed, "secs": secs, "other_errors": other,
                "over_budget": accepted > allowed,
            });
            record(out, row.clone());
            rows.push(row);
        }
    }

    // Logins: 20 at once, then one every two seconds, across addresses.
    {
        let (me, c) = world.member("LoginB", next_ip()).await?;
        c.close().await;
        let t0 = Instant::now();
        let (mut ok, mut refused) = (0, 0);
        let mut reasons = BTreeMap::new();
        for _ in 0..40 {
            match Client::login(srv.addr, &me, None, None).await {
                Ok(c) => {
                    ok += 1;
                    c.close().await;
                }
                Err(e) => {
                    refused += 1;
                    *reasons
                        .entry(format!("{e:#}").chars().take(120).collect::<String>())
                        .or_insert(0) += 1;
                }
            }
        }
        let secs = t0.elapsed().as_secs_f64();
        record(
            out,
            json!({"scenario": "budgets", "budget": "logins", "mode": "reconnect_40",
                   "ok": ok, "refused": refused, "allowed": (20.0 + 0.5 * secs + 1.0).floor(),
                   "secs": secs, "reasons": reasons}),
        );
    }

    // Requests: every frame, a malformed one included. 300 malformed frames
    // on each of eight connections; refusals counted for five seconds.
    {
        let (_, c0) = world.member("ReqB", next_ip()).await?;
        let me = c0.me.clone();
        let mut conns = vec![c0];
        for _ in 0..7 {
            conns.push(Client::login(srv.addr, &me, None, None).await?);
        }
        let t0 = Instant::now();
        let mut tasks = Vec::new();
        for mut c in conns {
            tasks.push(tokio::spawn(async move {
                for _ in 0..300 {
                    let _ =
                        c.ws.send(Message::Text("{\"t\":\"nonsense\"}".into()))
                            .await;
                }
                let frames = c.drain(Duration::from_secs(5)).await;
                frames.iter().filter(|f| f["t"] == "error").count()
            }));
        }
        let mut answered = 0;
        for t in tasks {
            answered += t.await?;
        }
        let secs = t0.elapsed().as_secs_f64();
        record(
            out,
            json!({"scenario": "budgets", "budget": "requests", "mode": "eight_parallel_malformed",
                   "sent": 2400, "answered": answered, "allowed": (60.0 + 30.0 * secs).floor(),
                   "secs": secs}),
        );
    }

    let alive = {
        let mut s = srv;
        let a = s.alive();
        s.stop().await;
        a
    };
    record(out, json!({"scenario": "budgets", "server_alive": alive}));
    Ok(())
}

// ---------------------------------------------------------------------------
// 2. Requests that change nothing

async fn audit(c: &mut Client) -> Option<usize> {
    c.send(&json!({"t": "audit_get", "limit": 1000}))
        .await
        .ok()?;
    let a = c.recv_t("audit", Duration::from_secs(5)).await.ok()?;
    a["entries"].as_array().map(|e| e.len())
}

async fn noop(out: &Path) -> Result<()> {
    let srv = Srv::start(out, "noop", &[]).await?;
    let mut world = World::new(srv.addr, &srv.claim).await?;
    let general = world.general.clone();
    let lounge = world.lounge.clone();
    let on = world.owner.act(&json!({"k": "tables", "on": true}));
    world.owner.send(&on).await?;
    world.owner.drain(Duration::from_millis(300)).await;
    let (a_id, mut a1) = world.member("Actor", attacker_ip(1)).await?;
    let mut a2 = Client::login(srv.addr, &a_id, None, None).await?;
    let (o_id, mut o) = world.member("Observer", attacker_ip(2)).await?;
    // A message by the observer to react to; a conversation to put away.
    let (m_id, v) = o.msg(&general, "observe me");
    o.send(&v).await?;
    a1.send(&json!({"t": "dm_open", "user": o_id.id})).await?;
    let dm = a1.recv_t("dm", Duration::from_secs(5)).await?;
    let dm_channel = dm["channel"]
        .as_str()
        .or(dm["dm"]["channel"].as_str())
        .unwrap_or("")
        .to_owned();
    let (_, v) = a1.msg(&dm_channel, "hello");
    a1.send(&v).await?;
    tokio::time::sleep(Duration::from_millis(500)).await;
    for c in [&mut a1, &mut a2, &mut o, &mut world.owner] {
        c.drain(Duration::from_millis(500)).await;
    }
    // Newest seq in general, for `read`.
    a1.send(&json!({"t": "history", "channel": general, "limit": 1}))
        .await?;
    let h = a1.recv_t("history", Duration::from_secs(5)).await?;
    let seq = h["messages"][0]["seq"].as_i64().unwrap_or(1);
    a1.drain(Duration::from_millis(300)).await;

    // (name, set-up frames sent once by the actor, the no-op sent three times, by owner?)
    let table = "noopTable0000000";
    let cases: Vec<(&str, Vec<Value>, Value, bool)> = vec![
        ("set_name same", vec![json!({"t": "set_name", "name": "Actor"})], json!({"t": "set_name", "name": "Actor"}), false),
        ("react on twice", vec![a1.react(&general, &m_id, "👍", true)], a1.react(&general, &m_id, "👍", true), false),
        ("react off when off", vec![a1.react(&general, &m_id, "🎉", false)], a1.react(&general, &m_id, "🎉", false), false),
        ("read same seq", vec![json!({"t": "read", "channel": general, "seq": seq})], json!({"t": "read", "channel": general, "seq": seq}), false),
        ("read older seq", vec![], json!({"t": "read", "channel": general, "seq": 0}), false),
        ("notify_set same", vec![json!({"t": "notify_set", "scope": "server", "level": "mentions"})], json!({"t": "notify_set", "scope": "server", "level": "mentions"}), false),
        ("notify_set default when default", vec![json!({"t": "notify_set", "scope": general, "level": null})], json!({"t": "notify_set", "scope": general, "level": null}), false),
        ("block off when not blocked", vec![], json!({"t": "block", "user": o_id.id, "on": false}), false),
        ("dm_policy same", vec![json!({"t": "dm_policy", "allow": "everyone"})], json!({"t": "dm_policy", "allow": "everyone"}), false),
        ("dm_archive on twice", vec![json!({"t": "dm_archive", "channel": dm_channel, "on": true})], json!({"t": "dm_archive", "channel": dm_channel, "on": true}), false),
        ("set_avatar none when none", vec![], json!({"t": "set_avatar", "data": null}), false),
        ("set_card none when none", vec![], json!({"t": "set_card", "data": null}), false),
        ("case_wear none when none", vec![], json!({"t": "case_wear", "id": null}), false),
        ("table_join same table same conn", vec![json!({"t": "table_join", "id": table, "channel": general})], json!({"t": "table_join", "id": table, "channel": general}), false),
        ("table_leave not seated", vec![json!({"t": "table_leave", "id": table})], json!({"t": "table_leave", "id": table}), false),
        ("voice_leave not in voice", vec![], json!({"t": "voice_leave"}), false),
        ("screen_stop not sharing", vec![], json!({"t": "screen_stop"}), false),
        ("screen_watch off not watching", vec![], json!({"t": "screen_watch", "user": o_id.id, "watch": false}), false),
        ("voice_join same channel again", vec![json!({"t": "voice_join", "channel": lounge, "sdp": OFFER})], json!({"t": "voice_join", "channel": lounge, "sdp": OFFER}), false),
        ("voice_state same", vec![json!({"t": "voice_state", "muted": true, "deafened": false})], json!({"t": "voice_state", "muted": true, "deafened": false}), false),
        ("history of unknown channel", vec![], json!({"t": "history", "channel": "nochannel0000000"}), false),
        ("read unknown channel", vec![], json!({"t": "read", "channel": "nochannel0000000", "seq": 5}), false),
        // Actions by the owner that state what already holds.
        ("act role same (owner)", vec![], world.owner.act(&json!({"k": "role", "user": a_id.id, "role": "member"})), true),
        ("act server_update same name (owner)", vec![], world.owner.act(&json!({"k": "server_update", "name": "Schatter"})), true),
        ("act channel_update same name (owner)", vec![], world.owner.act(&json!({"k": "channel_update", "id": general, "name": "general"})), true),
        ("act voice_mute off when not muted (owner)", vec![], world.owner.act(&json!({"k": "voice_mute", "user": a_id.id, "on": false})), true),
        ("act unban not banned (owner)", vec![], world.owner.act(&json!({"k": "unban", "user": a_id.id})), true),
        ("act tables on when on (owner)", vec![], world.owner.act(&json!({"k": "tables", "on": true})), true),
        ("act group_member off when not in (owner)", vec![], world.owner.act(&json!({"k": "group_member", "group": "nogroup000000000", "user": a_id.id, "on": false})), true),
        ("act timeout none when none (owner)", vec![], world.owner.act(&json!({"k": "timeout", "user": a_id.id, "until": null})), true),
    ];
    // What the server name is: read it from ready, so "same name" is the same.
    let server_name = world.owner.ready["server"]["name"]
        .as_str()
        .unwrap_or("")
        .to_owned();
    for (name, setup, noop_frame, by_owner) in cases {
        let mut noop_frame = noop_frame;
        if name.starts_with("act server_update") {
            noop_frame = world
                .owner
                .act(&json!({"k": "server_update", "name": server_name}));
        }
        for f in &setup {
            a1.send(f).await?;
        }
        tokio::time::sleep(Duration::from_millis(600)).await;
        for c in [&mut a1, &mut a2, &mut o, &mut world.owner] {
            c.drain(Duration::from_millis(400)).await;
        }
        let audit_before = audit(&mut world.owner).await;
        world.owner.drain(Duration::from_millis(200)).await;
        let log_before = srv.log_bytes();
        // Three times. Actions need fresh ids, so resign each time.
        for _ in 0..3 {
            if by_owner {
                let inner: Value =
                    serde_json::from_str(noop_frame["act"].as_str().unwrap_or("{}"))?;
                let f = world.owner.act(&inner);
                world.owner.send(&f).await?;
            } else {
                a1.send(&noop_frame).await?;
            }
        }
        let wait = Duration::from_millis(1200);
        let (r_a1, r_a2, r_o, r_owner) = tokio::join!(
            a1.drain(wait),
            a2.drain(wait),
            o.drain(wait),
            world.owner.drain(wait)
        );
        let audit_after = audit(&mut world.owner).await;
        world.owner.drain(Duration::from_millis(200)).await;
        let kinds = |v: &Vec<Value>| {
            v.iter()
                .map(|f| {
                    if f["t"] == "error" {
                        format!("error:{}", f["code"].as_str().unwrap_or(""))
                    } else {
                        f["t"].as_str().unwrap_or("?").to_owned()
                    }
                })
                .collect::<Vec<_>>()
        };
        let (sender, others_own, observer, owner) = if by_owner {
            (kinds(&r_owner), Vec::new(), kinds(&r_o), kinds(&r_a1))
        } else {
            (kinds(&r_a1), kinds(&r_a2), kinds(&r_o), kinds(&r_owner))
        };
        let log_grew = srv.log_bytes() - log_before;
        let audit_grew = match (audit_before, audit_after) {
            (Some(a), Some(b)) => b as i64 - a as i64,
            _ => -1,
        };
        let told_others = !observer.is_empty() || !owner.is_empty();
        record(
            out,
            json!({"scenario": "noop", "case": name, "sent": 3,
                   "to_sender": sender, "to_senders_other_conn": others_own,
                   "to_observer": observer, "to_third": owner,
                   "audit_entries_added": audit_grew, "log_bytes_added": log_grew,
                   "told_others": told_others}),
        );
    }
    let alive = {
        let mut s = srv;
        let a = s.alive();
        s.stop().await;
        a
    };
    record(out, json!({"scenario": "noop", "server_alive": alive}));
    Ok(())
}

// ---------------------------------------------------------------------------
// 3. Resource pressure, with an honest member timing its requests

async fn read_all(c: &mut Client, until: tokio::time::Instant) {
    while tokio::time::Instant::now() < until {
        if c.recv(until.saturating_duration_since(tokio::time::Instant::now()))
            .await
            .is_err()
        {
            break;
        }
    }
}

async fn pressure(out: &Path, kind: &str, n: usize, secs: u64) -> Result<()> {
    let label = format!("{kind}-{n}");
    let mut srv = Srv::start(out, &label, &[]).await?;
    let mut world = World::new(srv.addr, &srv.claim).await?;
    let general = world.general.clone();
    let (honest, c) = world.member("Honest", LOCAL).await?;
    c.close().await;

    // History worth asking for: 2000 messages of 4000 characters.
    if kind == "history" {
        let text = "h".repeat(4000);
        let mut fill: Vec<_> = Vec::new();
        for i in 0..40 {
            let (id, c) = world
                .member(&format!("Filler{i}"), attacker_ip(5000 + i))
                .await?;
            fill.push((id, c));
        }
        let per = 2000 / fill.len();
        let mut tasks = Vec::new();
        for (_, mut c) in fill {
            let general = general.clone();
            let text = text.clone();
            tasks.push(tokio::spawn(async move {
                let mut sent = 0;
                while sent < per {
                    let (_, v) = c.msg(&general, &text);
                    let _ = c.send(&v).await;
                    sent += 1;
                    // Two a second after the first eight.
                    if sent > 8 {
                        read_all(
                            &mut c,
                            tokio::time::Instant::now() + Duration::from_millis(505),
                        )
                        .await;
                    }
                }
                c.close().await;
            }));
        }
        for t in tasks {
            t.await?;
        }
        eprintln!("history filled");
    }

    // The attacking members, each from its own address.
    let mut members = Vec::new();
    for i in 0..n {
        let (id, c) = world.member(&format!("M{i}"), attacker_ip(i)).await?;
        members.push((id, c));
    }
    world.owner.drain(Duration::from_millis(100)).await;
    // The quiet baseline first.
    let p = Probe::start(srv.addr, honest.clone(), general.clone());
    // Everyone reads meanwhile.
    let quiet_until = tokio::time::Instant::now() + Duration::from_secs(10);
    let mut readers = Vec::new();
    for (_, mut c) in members.drain(..) {
        readers.push(tokio::spawn(async move {
            read_all(&mut c, quiet_until).await;
            c
        }));
    }
    let mon = Monitor::start(srv.pid);
    tokio::time::sleep_until(quiet_until).await;
    let mut conns = Vec::new();
    for r in readers {
        conns.push(r.await?);
    }
    let base_usage = mon.finish();
    let base = p.finish().await;
    eprintln!("baseline: {}", base.summary());

    let log_before = srv.log_bytes();
    let mon = Monitor::start(srv.pid);
    let p = Probe::start(srv.addr, honest.clone(), general.clone());
    let until = tokio::time::Instant::now() + Duration::from_secs(secs);
    let stats = Arc::new(Stats::default());
    let mut tasks = Vec::new();
    match kind {
        "idle" => {
            for mut c in conns {
                tasks.push(tokio::spawn(async move { read_all(&mut c, until).await }));
            }
        }
        "history" => {
            for c in conns {
                tasks.push(tokio::spawn(history_flood(
                    c,
                    general.clone(),
                    until,
                    stats.clone(),
                )));
            }
        }
        "write" => {
            for c in conns {
                tasks.push(tokio::spawn(write_flood(
                    c,
                    general.clone(),
                    until,
                    stats.clone(),
                )));
            }
        }
        "upload" => {
            for c in conns {
                tasks.push(tokio::spawn(upload_flood(
                    c,
                    srv.addr,
                    general.clone(),
                    until,
                    stats.clone(),
                )));
            }
        }
        "slowread" => {
            // Each attacking member opens eight connections that never read.
            // Twenty writers give them something to hold.
            let mut ids = Vec::new();
            for c in conns {
                ids.push(c.me.clone());
                c.close().await;
            }
            for me in ids {
                for _ in 0..8 {
                    tasks.push(tokio::spawn(slow_reader(
                        srv.addr,
                        me.clone(),
                        until,
                        stats.clone(),
                    )));
                }
            }
            for i in 0..20 {
                let (_, c) = world
                    .member(&format!("Writer{i}"), attacker_ip(6000 + i))
                    .await?;
                tasks.push(tokio::spawn(write_flood(
                    c,
                    general.clone(),
                    until,
                    stats.clone(),
                )));
            }
        }
        "churn" => {
            let mut ids = Vec::new();
            for c in conns {
                ids.push(c.me.clone());
                c.close().await;
            }
            for (i, me) in ids.into_iter().enumerate() {
                tasks.push(tokio::spawn(churn(srv.addr, me, i, until, stats.clone())));
            }
        }
        "idleconn" => {
            // Eight connections a member, each kept by a ping a minute, and
            // as many bare TCP connections from each address as it may hold.
            let mut ids = Vec::new();
            for c in conns {
                ids.push(c.me.clone());
                c.close().await;
            }
            for (i, me) in ids.into_iter().enumerate() {
                for _ in 0..8 {
                    tasks.push(tokio::spawn(idle_member_conn(
                        srv.addr,
                        me.clone(),
                        until,
                        stats.clone(),
                    )));
                }
                tasks.push(tokio::spawn(slowloris(
                    srv.addr,
                    attacker_ip(i),
                    until,
                    stats.clone(),
                )));
            }
        }
        other => anyhow::bail!("unknown pressure {other}"),
    }
    for t in tasks {
        let _ = t.await;
    }
    let usage = mon.finish();
    let lat = p.finish().await;
    let alive = srv.alive();
    let log_added = srv.log_bytes() - log_before;
    let log_text = srv.log_tail_from(log_before);
    let panics = log_text.matches("panicked").count();
    let (p50, p99) = lat.all();
    let (b50, b99) = base.all();
    let (l50, l99) = lat.login();
    record(
        out,
        json!({
            "scenario": "pressure", "kind": kind, "members": n, "secs": secs,
            "baseline": {"p50_ms": b50, "p99_ms": b99, "rss_mb": base_usage.rss_end_mb, "cpu_pct": base_usage.cpu_mean_pct, "detail": base.summary()},
            "attack": {"p50_ms": p50, "p99_ms": p99, "login_p50_ms": l50, "login_p99_ms": l99, "detail": lat.summary()},
            "server": {"rss_start_mb": usage.rss_start_mb, "rss_peak_mb": usage.rss_peak_mb, "rss_end_mb": usage.rss_end_mb,
                       "cpu_mean_pct": usage.cpu_mean_pct, "cpu_peak_pct": usage.cpu_peak_pct,
                       "threads_peak": usage.threads_peak, "fds_peak": usage.fds_peak,
                       "rss_curve": usage.rss_curve},
            "attacker": stats.json(),
            "server_alive": alive, "log_bytes_added": log_added, "panics_in_log": panics,
            "log_sample": log_text.lines().take(5).collect::<Vec<_>>(),
        }),
    );
    // A minute after: does memory come back?
    let mon = Monitor::start(srv.pid);
    tokio::time::sleep(Duration::from_secs(15)).await;
    let after = mon.finish();
    record(
        out,
        json!({"scenario": "pressure", "kind": kind, "members": n, "rss_15s_after_mb": after.rss_end_mb}),
    );
    srv.stop().await;
    Ok(())
}

#[derive(Default)]
struct Stats {
    sent: AtomicU64,
    limited: AtomicU64,
    errors: AtomicU64,
    bytes_in: AtomicU64,
    bytes_out: AtomicU64,
    connects: AtomicU64,
    refused: AtomicU64,
    dropped: AtomicU64,
    /// Milliseconds from opening to being closed by the server, summed, and
    /// how many.
    closed_ms: AtomicU64,
    closed_n: AtomicU64,
}

impl Stats {
    fn json(&self) -> Value {
        let g = |a: &AtomicU64| a.load(Ordering::Relaxed);
        json!({"sent": g(&self.sent), "rate_limited": g(&self.limited), "other_errors": g(&self.errors),
               "bytes_in": g(&self.bytes_in), "bytes_out": g(&self.bytes_out),
               "connects": g(&self.connects), "refused": g(&self.refused), "dropped_by_server": g(&self.dropped),
               "mean_ms_until_closed": if g(&self.closed_n) > 0 { g(&self.closed_ms) / g(&self.closed_n) } else { 0 }})
    }
}

/// Reads what arrived without waiting, counting refusals.
fn count(stats: &Stats, frame: &Message) {
    if let Message::Text(t) = frame {
        stats.bytes_in.fetch_add(t.len() as u64, Ordering::Relaxed);
        if t.as_str().starts_with("{\"t\":\"error\"") {
            if t.as_str().contains("rate_limited") {
                stats.limited.fetch_add(1, Ordering::Relaxed);
            } else {
                stats.errors.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
}

async fn history_flood(
    mut c: Client,
    channel: String,
    until: tokio::time::Instant,
    stats: Arc<Stats>,
) {
    let mut tick = tokio::time::interval(Duration::from_millis(33));
    let mut k = 0i64;
    loop {
        tokio::select! {
            _ = tick.tick() => {
                if tokio::time::Instant::now() >= until { break; }
                k += 1;
                let before = 2100 - (k * 37) % 2000;
                let v = json!({"t": "history", "channel": channel, "before": before, "limit": 50});
                if c.send(&v).await.is_err() { break; }
                stats.sent.fetch_add(1, Ordering::Relaxed);
            }
            f = c.ws.next() => match f {
                Some(Ok(f)) => count(&stats, &f),
                _ => { stats.dropped.fetch_add(1, Ordering::Relaxed); break; }
            }
        }
    }
    c.close().await;
}

async fn write_flood(
    mut c: Client,
    channel: String,
    until: tokio::time::Instant,
    stats: Arc<Stats>,
) {
    // Three a second against a budget of two: the most it will take.
    let mut tick = tokio::time::interval(Duration::from_millis(333));
    let text = "w".repeat(4000);
    let meta = json!({"x": "m".repeat(4000)}).to_string();
    loop {
        tokio::select! {
            _ = tick.tick() => {
                if tokio::time::Instant::now() >= until { break; }
                let v = c.msg_meta(&channel, &meta, &text);
                if c.send(&v).await.is_err() { break; }
                stats.sent.fetch_add(1, Ordering::Relaxed);
            }
            f = c.ws.next() => match f {
                Some(Ok(f)) => count(&stats, &f),
                _ => { stats.dropped.fetch_add(1, Ordering::Relaxed); break; }
            }
        }
    }
    c.close().await;
}

async fn http_put(ip: IpAddr, addr: SocketAddr, path: &str, body: &[u8]) -> Result<u16> {
    let mut s = client::tcp_from(ip, addr, None).await?;
    let head = format!(
        "PUT {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    s.write_all(head.as_bytes()).await?;
    s.write_all(body).await?;
    let mut buf = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(30), s.read_to_end(&mut buf)).await;
    let text = String::from_utf8_lossy(&buf);
    Ok(text
        .split_whitespace()
        .nth(1)
        .and_then(|c| c.parse().ok())
        .unwrap_or(0))
}

async fn upload_flood(
    mut c: Client,
    addr: SocketAddr,
    channel: String,
    until: tokio::time::Instant,
    stats: Arc<Stats>,
) {
    const SIZE: usize = 2 * 1024 * 1024;
    while tokio::time::Instant::now() < until {
        let mut data = vec![0u8; SIZE];
        getrandom::fill(&mut data).unwrap();
        let sha = hex::encode(sha2::Sha256::digest(&data));
        let id = new_id();
        if c.send(
            &json!({"t": "file_begin", "id": id, "channel": channel, "size": SIZE, "sha256": sha}),
        )
        .await
        .is_err()
        {
            break;
        }
        stats.sent.fetch_add(1, Ordering::Relaxed);
        let ticket = loop {
            match c
                .recv(
                    until.saturating_duration_since(tokio::time::Instant::now())
                        + Duration::from_secs(1),
                )
                .await
            {
                Ok(v) if v["t"] == "file_ticket" => break v["url"].as_str().map(str::to_owned),
                Ok(v) if v["t"] == "error" => {
                    if v["code"] == "rate_limited" {
                        stats.limited.fetch_add(1, Ordering::Relaxed);
                    } else {
                        stats.errors.fetch_add(1, Ordering::Relaxed);
                    }
                    tokio::time::sleep(Duration::from_millis(500)).await;
                    break None;
                }
                Ok(_) => continue,
                Err(_) => break None,
            }
        };
        let Some(url) = ticket else { continue };
        let path = url
            .find("/api/upload/")
            .map(|i| url[i..].to_owned())
            .unwrap_or(url);
        let mut at = 0;
        while at < SIZE {
            let end = (at + 512 * 1024).min(SIZE);
            let sep = if path.contains('?') { '&' } else { '?' };
            match http_put(
                c.me.ip,
                addr,
                &format!("{path}{sep}at={at}"),
                &data[at..end],
            )
            .await
            {
                Ok(200..=299) => {
                    stats
                        .bytes_out
                        .fetch_add((end - at) as u64, Ordering::Relaxed);
                    at = end;
                }
                _ => {
                    stats.errors.fetch_add(1, Ordering::Relaxed);
                    break;
                }
            }
        }
    }
    c.close().await;
}

/// A connection with a tiny receive buffer that never reads, and says
/// `active` every twenty seconds so it is not idle. When the server drops
/// it, it comes back.
async fn slow_reader(
    addr: SocketAddr,
    me: Identity,
    until: tokio::time::Instant,
    stats: Arc<Stats>,
) {
    while tokio::time::Instant::now() < until {
        let opened = Instant::now();
        stats.connects.fetch_add(1, Ordering::Relaxed);
        let Ok(c) = Client::login_with(addr, &me, None, None, Some(4096)).await else {
            stats.refused.fetch_add(1, Ordering::Relaxed);
            tokio::time::sleep(Duration::from_secs(2)).await;
            continue;
        };
        let (mut sink, stream) = c.ws.split();
        loop {
            if tokio::time::Instant::now() >= until {
                // Keep the unread stream alive until here.
                drop(stream);
                return;
            }
            tokio::time::sleep(
                Duration::from_secs(20)
                    .min(until.saturating_duration_since(tokio::time::Instant::now())),
            )
            .await;
            if sink
                .send(Message::Text("{\"t\":\"active\"}".into()))
                .await
                .is_err()
            {
                stats.dropped.fetch_add(1, Ordering::Relaxed);
                stats
                    .closed_ms
                    .fetch_add(opened.elapsed().as_millis() as u64, Ordering::Relaxed);
                stats.closed_n.fetch_add(1, Ordering::Relaxed);
                break;
            }
        }
        drop(stream);
    }
}

/// As fast as it goes: a bare TCP connection opened and closed, a WebSocket
/// that says hello and goes, and a full login by this member.
async fn churn(
    addr: SocketAddr,
    me: Identity,
    i: usize,
    until: tokio::time::Instant,
    stats: Arc<Stats>,
) {
    let ip = attacker_ip(i);
    let mut k = 0u64;
    while tokio::time::Instant::now() < until {
        k += 1;
        stats.connects.fetch_add(1, Ordering::Relaxed);
        let ok = match k % 3 {
            0 => client::tcp_from(ip, addr, None).await.is_ok(),
            1 => match client::ws_from(ip, addr, None).await {
                Ok(mut ws) => {
                    let _ = client::send(&mut ws, &json!({"t": "hello", "nonce": random_hex(32)}))
                        .await;
                    let _ = ws.close(None).await;
                    true
                }
                Err(_) => false,
            },
            _ => match Client::login(addr, &me, None, None).await {
                Ok(c) => {
                    c.close().await;
                    true
                }
                Err(_) => false,
            },
        };
        if !ok {
            stats.refused.fetch_add(1, Ordering::Relaxed);
        }
    }
}

async fn idle_member_conn(
    addr: SocketAddr,
    me: Identity,
    until: tokio::time::Instant,
    stats: Arc<Stats>,
) {
    stats.connects.fetch_add(1, Ordering::Relaxed);
    let Ok(mut c) = Client::login(addr, &me, None, None).await else {
        stats.refused.fetch_add(1, Ordering::Relaxed);
        return;
    };
    let mut ping = tokio::time::interval(Duration::from_secs(55));
    loop {
        tokio::select! {
            _ = tokio::time::sleep_until(until) => break,
            _ = ping.tick() => { let _ = c.ws.send(Message::Ping(vec![1].into())).await; }
            f = c.ws.next() => match f {
                Some(Ok(f)) => count(&stats, &f),
                _ => { stats.dropped.fetch_add(1, Ordering::Relaxed); break; }
            }
        }
    }
}

/// Bare TCP connections from one address that send a byte every five
/// seconds of a request that never ends, until the server closes them.
async fn slowloris(addr: SocketAddr, ip: IpAddr, until: tokio::time::Instant, stats: Arc<Stats>) {
    let mut tasks = Vec::new();
    for _ in 0..70 {
        let stats = stats.clone();
        tasks.push(tokio::spawn(async move {
            stats.connects.fetch_add(1, Ordering::Relaxed);
            let opened = Instant::now();
            let Ok(mut s) = client::tcp_from(ip, addr, None).await else {
                stats.refused.fetch_add(1, Ordering::Relaxed);
                return;
            };
            let req = b"GET /ws HTTP/1.1\r\nHost: x\r\nX-Slow: ";
            let mut i = 0;
            let mut buf = [0u8; 64];
            while tokio::time::Instant::now() < until {
                let b = [req.get(i).copied().unwrap_or(b'a')];
                i += 1;
                if s.write_all(&b).await.is_err() {
                    break;
                }
                match tokio::time::timeout(Duration::from_secs(5), s.read(&mut buf)).await {
                    Ok(Ok(0)) | Ok(Err(_)) => break,
                    _ => {}
                }
            }
            if tokio::time::Instant::now() < until {
                stats
                    .closed_ms
                    .fetch_add(opened.elapsed().as_millis() as u64, Ordering::Relaxed);
                stats.closed_n.fetch_add(1, Ordering::Relaxed);
                stats.dropped.fetch_add(1, Ordering::Relaxed);
            }
        }));
    }
    for t in tasks {
        let _ = t.await;
    }
}

// ---------------------------------------------------------------------------
// 4. Survival: frames no honest client sends

async fn raw_text(ws: &mut client::Ws, bytes: Vec<u8>) -> Result<()> {
    let frame = Frame::message(bytes, OpCode::Data(Data::Text), true);
    ws.send(Message::Frame(frame)).await?;
    Ok(())
}

/// What the connection got back within two seconds: frames, and whether it
/// was closed.
async fn outcome(ws: &mut client::Ws) -> Value {
    let mut got = Vec::new();
    let end = tokio::time::Instant::now() + Duration::from_secs(2);
    let closed = loop {
        match tokio::time::timeout_at(end, ws.next()).await {
            Err(_) => break false,
            Ok(None) | Ok(Some(Err(_))) => break true,
            Ok(Some(Ok(Message::Close(_)))) => break true,
            Ok(Some(Ok(Message::Text(t)))) => {
                let s = t.as_str();
                got.push(s.chars().take(160).collect::<String>());
            }
            Ok(Some(Ok(_))) => {}
        }
    };
    json!({"frames": got.len(), "first": got.first(), "closed": closed})
}

async fn malformed(out: &Path) -> Result<()> {
    let mut srv = Srv::start(out, "malformed", &[]).await?;
    let mut world = World::new(srv.addr, &srv.claim).await?;
    let general = world.general.clone();
    let lounge = world.lounge.clone();
    let (me, c) = world.member("Mallory", attacker_ip(1)).await?;
    c.close().await;
    world.owner.drain(Duration::from_millis(300)).await;

    let deep = |n: usize| format!("{}{}", "[".repeat(n), "]".repeat(n)).into_bytes();
    let pre: Vec<(&str, Vec<u8>)> = vec![
        ("pre: not json", b"garbage".to_vec()),
        (
            "pre: auth before hello",
            json!({"t": "auth", "user": "x", "sig": "y", "name": "z", "host": "h"})
                .to_string()
                .into_bytes(),
        ),
        (
            "pre: hello with 300 kB nonce",
            json!({"t": "hello", "nonce": "a".repeat(300_000)})
                .to_string()
                .into_bytes(),
        ),
        ("pre: frame of 400 kB", vec![b'a'; 400_000]),
        ("pre: nested 100000 deep", deep(100_000)),
        ("pre: invalid utf-8", vec![0xff, 0xfe, 0x7b, 0x7d]),
    ];
    let post: Vec<(&str, Vec<u8>)> = vec![
        ("frame one byte over the limit", { let mut v = json!({"t": "set_name", "name": ""}).to_string().into_bytes(); let pad = 354 * 1024 + 1 - v.len(); v.splice(22..22, std::iter::repeat_n(b' ', pad)); v }),
        ("frame of 2 MB", vec![b' '; 2_000_000]),
        ("nested 100000 deep", deep(100_000)),
        ("nested 127 deep", deep(127)),
        ("invalid utf-8", vec![0x7b, 0xff, 0x7d]),
        ("number 1e999", br#"{"t":"history","channel":"x","limit":1e999}"#.to_vec()),
        ("limit u32 max", json!({"t": "history", "channel": general, "limit": u32::MAX}).to_string().into_bytes()),
        ("before i64 min", json!({"t": "history", "channel": general, "before": i64::MIN}).to_string().into_bytes()),
        ("after i64 max", json!({"t": "history", "channel": general, "after": i64::MAX}).to_string().into_bytes()),
        ("read seq i64 max", json!({"t": "read", "channel": general, "seq": i64::MAX}).to_string().into_bytes()),
        ("read seq i64 min", json!({"t": "read", "channel": general, "seq": i64::MIN}).to_string().into_bytes()),
        ("audit before i64 min", json!({"t": "audit_get", "before": i64::MIN, "limit": u32::MAX}).to_string().into_bytes()),
        ("members_get 20000 ids", json!({"t": "members_get", "ids": vec!["a".repeat(64); 20000]}).to_string().into_bytes()),
        ("messages_get 20000 ids", json!({"t": "messages_get", "channel": general, "ids": vec!["a".repeat(16); 20000]}).to_string().into_bytes()),
        ("kept_get channel 300 kB", json!({"t": "kept_get", "channel": "c".repeat(300_000)}).to_string().into_bytes()),
        ("kept_get channel a list", json!({"t": "kept_get", "channel": vec![general.clone(); 20000]}).to_string().into_bytes()),
        ("send ts i64 max", json!({"t": "send", "channel": general, "id": new_id(), "ts": i64::MAX, "content": "x", "sig": "00"}).to_string().into_bytes()),
        ("send ts negative", json!({"t": "send", "channel": general, "id": new_id(), "ts": -1, "content": "x", "sig": "00"}).to_string().into_bytes()),
        ("file_begin size u64 max", json!({"t": "file_begin", "id": new_id(), "channel": general, "size": u64::MAX, "sha256": random_hex(32)}).to_string().into_bytes()),
        ("eph_piece at u64 max", json!({"t": "eph_piece", "id": new_id(), "file": u32::MAX, "at": u64::MAX, "data": "AAAA"}).to_string().into_bytes()),
        ("eph ttl u32 max", json!({"t": "eph", "channel": general, "id": new_id(), "ts": 1, "ttl": u32::MAX, "content": "x", "sig": "00"}).to_string().into_bytes()),
        ("table_send 300 kB base64", json!({"t": "table_send", "id": "tableX0000000000", "data": "A".repeat(300_000)}).to_string().into_bytes()),
        ("set_avatar 300 kB garbage", json!({"t": "set_avatar", "data": "A".repeat(300_000)}).to_string().into_bytes()),
        ("set_avatar not base64", json!({"t": "set_avatar", "data": "!!!!"}).to_string().into_bytes()),
        ("voice_join 32 kB garbage sdp", json!({"t": "voice_join", "channel": lounge, "sdp": "v=0\r\n".repeat(6000)}).to_string().into_bytes()),
        ("voice_sdp unasked 128 kB", json!({"t": "voice_sdp", "sdp": "m=audio 9 UDP/TLS/RTP/SAVPF 111\r\n".repeat(3800)}).to_string().into_bytes()),
        ("press 300 kB fields", json!({"t": "press", "channel": "a".repeat(100_000), "msg": "b".repeat(100_000), "button": "c".repeat(100_000), "id": new_id(), "ts": 1, "sig": "00"}).to_string().into_bytes()),
        ("poke self", json!({"t": "poke", "to": me.id, "id": new_id(), "ts": 1, "text": "", "sig": "00"}).to_string().into_bytes()),
        ("commands_set 300 kB", json!({"t": "commands_set", "ts": 1, "commands": "x".repeat(300_000), "sig": "00"}).to_string().into_bytes()),
        ("commands_set nested", json!({"t": "commands_set", "ts": 1, "commands": "[".repeat(16_000), "sig": "00"}).to_string().into_bytes()),
        ("bot_commands garbage channel", json!({"t": "bot_commands", "channel": "\u{202e}".repeat(50)}).to_string().into_bytes()),
        ("act garbage json", json!({"t": "act", "id": new_id(), "ts": 1, "act": "{\"k\":", "sig": "00"}).to_string().into_bytes()),
        ("act 300 kB", json!({"t": "act", "id": new_id(), "ts": 1, "act": "x".repeat(300_000), "sig": "00"}).to_string().into_bytes()),
        ("unknown t", br#"{"t":"\u0000\u202e"}"#.to_vec()),
        ("duplicate keys", br#"{"t":"history","t":"read","channel":"x","channel":"y","seq":1}"#.to_vec()),
        ("hello again", json!({"t": "hello", "nonce": random_hex(32)}).to_string().into_bytes()),
        ("dm_open self", json!({"t": "dm_open", "user": me.id}).to_string().into_bytes()),
        ("screen_watch garbage user", json!({"t": "screen_watch", "user": "\u{202e}".repeat(50), "watch": true}).to_string().into_bytes()),
        ("table_join bad id", json!({"t": "table_join", "id": "../../etc", "channel": general}).to_string().into_bytes()),
        ("block 300 kB user", json!({"t": "block", "user": "a".repeat(300_000), "on": true}).to_string().into_bytes()),
    ];

    let log0 = srv.log_bytes();
    for (name, bytes) in pre {
        let before = srv.log_bytes();
        let mut ws = client::ws_from(attacker_ip(2), srv.addr, None).await?;
        let r = raw_text(&mut ws, bytes).await;
        let o = outcome(&mut ws).await;
        record(
            out,
            json!({"scenario": "malformed", "case": name, "sent": r.is_ok(), "outcome": o,
                           "alive": srv.alive(), "log_bytes_added": srv.log_bytes() - before}),
        );
    }
    for (name, bytes) in post {
        let before = srv.log_bytes();
        let mut c = Client::login(srv.addr, &me, None, None).await?;
        let r = raw_text(&mut c.ws, bytes).await;
        let o = outcome(&mut c.ws).await;
        // Still answers?
        let mut check = Client::login(srv.addr, &world.owner.me, None, None).await;
        let ok = match &mut check {
            Ok(c) => {
                c.send(&json!({"t": "history", "channel": general, "limit": 1}))
                    .await
                    .is_ok()
                    && c.recv_t("history", Duration::from_secs(5)).await.is_ok()
            }
            Err(_) => false,
        };
        if let Ok(c) = check {
            c.close().await;
        }
        record(
            out,
            json!({"scenario": "malformed", "case": name, "sent": r.is_ok(), "outcome": o,
                           "alive": srv.alive(), "server_answers": ok, "log_bytes_added": srv.log_bytes() - before}),
        );
        let _ = tokio::time::timeout(Duration::from_secs(1), c.ws.close(None)).await;
    }

    // WebSocket-level abuse.
    {
        let before = srv.log_bytes();
        let mut c = Client::login(srv.addr, &me, None, None).await?;
        // A message in 20000 fragments of 20 bytes.
        let mut sent = 0;
        let first = Frame::message(
            b"{\"t\":\"history\",\"x\":\"".to_vec(),
            OpCode::Data(Data::Text),
            false,
        );
        if c.ws.send(Message::Frame(first)).await.is_ok() {
            sent += 1;
        }
        for _ in 0..20000 {
            let f = Frame::message(vec![b'a'; 20], OpCode::Data(Data::Continue), false);
            if c.ws.send(Message::Frame(f)).await.is_err() {
                break;
            }
            sent += 1;
        }
        let o = outcome(&mut c.ws).await;
        record(
            out,
            json!({"scenario": "malformed", "case": "20000 continuation frames (400 kB)", "fragments_sent": sent, "outcome": o, "alive": srv.alive(), "log_bytes_added": srv.log_bytes() - before}),
        );

        let before = srv.log_bytes();
        let c = Client::login(srv.addr, &me, None, None).await?;
        let t0 = Instant::now();
        let (mut sink, mut stream) = c.ws.split();
        // 2000 pings at once, read concurrently.
        let pings = 2000;
        let sender = tokio::spawn(async move {
            for _ in 0..2000 {
                if sink
                    .send(Message::Ping(vec![7u8; 16].into()))
                    .await
                    .is_err()
                {
                    break;
                }
            }
            sink
        });
        // Pongs as they come, per second: every frame, a ping included,
        // is to count against `requests` (60, then 30 a second).
        let mut per_sec = vec![0u32; 13];
        let end = tokio::time::Instant::now() + Duration::from_secs(10);
        while let Ok(Some(Ok(m))) = tokio::time::timeout_at(end, stream.next()).await {
            if matches!(m, Message::Pong(_)) {
                per_sec[(t0.elapsed().as_secs() as usize).min(12)] += 1;
            }
        }
        let _ = sender.await;
        let pongs: u32 = per_sec.iter().sum();
        record(
            out,
            json!({"scenario": "malformed", "case": "2000 pings at once", "pings": pings, "pongs_in_13s": pongs, "pongs_per_second": per_sec,
                           "requests_budget_would_allow": 60 + 30 * 13, "alive": srv.alive(), "log_bytes_added": srv.log_bytes() - before}),
        );

        let before = srv.log_bytes();
        let mut c = Client::login(srv.addr, &me, None, None).await?;
        let t0 = Instant::now();
        let mut bins = 0;
        while t0.elapsed() < Duration::from_secs(2) {
            if c.ws
                .send(Message::Binary(vec![0u8; 100_000].into()))
                .await
                .is_err()
            {
                break;
            }
            bins += 1;
        }
        let o = outcome(&mut c.ws).await;
        record(
            out,
            json!({"scenario": "malformed", "case": "binary frames of 100 kB for 2 s", "sent": bins, "outcome": o, "alive": srv.alive(), "log_bytes_added": srv.log_bytes() - before}),
        );
    }

    // Voice signalling with nonsense, many times over, then a real check
    // that voice still answers.
    {
        let before = srv.log_bytes();
        let mut c = Client::login(srv.addr, &me, None, None).await?;
        let mut answers = 0;
        for i in 0..10 {
            let _ = c
                .send(&json!({"t": "voice_join", "channel": lounge, "sdp": OFFER}))
                .await;
            for _ in 0..5 {
                let junk = match i % 3 {
                    0 => "v=0\r\n".to_owned(),
                    1 => OFFER.replace("a=ice-ufrag", "a=ice-ufrag-x"),
                    _ => OFFER.replace("m=audio", "m=video").repeat(30),
                };
                let _ = c.send(&json!({"t": "voice_sdp", "sdp": junk})).await;
                let _ = c.send(&json!({"t": "screen_start", "audio": true})).await;
                let _ = c
                    .send(&json!({"t": "screen_watch", "user": me.id, "watch": true}))
                    .await;
                let _ = c
                    .send(&json!({"t": "voice_state", "muted": i % 2 == 0, "deafened": true}))
                    .await;
            }
            for f in c.drain(Duration::from_millis(300)).await {
                if f["t"] == "voice_answer" {
                    answers += 1;
                }
            }
            let _ = c.send(&json!({"t": "voice_leave"})).await;
        }
        let mut check = Client::login(srv.addr, &world.owner.me, None, None).await?;
        check
            .send(&json!({"t": "voice_join", "channel": lounge, "sdp": OFFER}))
            .await?;
        let ok = check
            .recv_t("voice_answer", Duration::from_secs(5))
            .await
            .is_ok();
        record(
            out,
            json!({"scenario": "malformed", "case": "voice signalling nonsense x50", "answers": answers,
                           "voice_still_answers": ok, "alive": srv.alive(), "log_bytes_added": srv.log_bytes() - before,
                           "log": srv.log_tail_from(before).lines().take(5).collect::<Vec<_>>()}),
        );
    }

    // HTTP-level nonsense.
    {
        let before = srv.log_bytes();
        let mut codes = BTreeMap::new();
        let reqs: Vec<Vec<u8>> = vec![
            b"GARBAGE\r\n\r\n".to_vec(),
            format!("GET /{} HTTP/1.1\r\nHost: x\r\n\r\n", "a".repeat(100_000)).into_bytes(),
            format!("GET / HTTP/1.1\r\nHost: x\r\nX: {}\r\n\r\n", "a".repeat(1_000_000)).into_bytes(),
            b"GET /ws HTTP/1.1\r\nHost: x\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\n\r\n".to_vec(),
            b"PUT /api/upload/nothing?at=0 HTTP/1.1\r\nHost: x\r\nContent-Length: 999999999\r\n\r\n".to_vec(),
            b"GET /f/../../etc/passwd/x HTTP/1.1\r\nHost: x\r\n\r\n".to_vec(),
            b"GET /api/avatar/%00%ff HTTP/1.1\r\nHost: x\r\n\r\n".to_vec(),
            b"GET / HTTP/2.0\r\nHost: x\r\n\r\n".to_vec(),
            b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n".to_vec(),
        ];
        for r in reqs {
            let mut s = client::tcp_from(attacker_ip(3), srv.addr, None).await?;
            let _ = s.write_all(&r).await;
            let mut buf = vec![0u8; 256];
            let n = tokio::time::timeout(Duration::from_secs(3), s.read(&mut buf))
                .await
                .ok()
                .and_then(|r| r.ok())
                .unwrap_or(0);
            let line = String::from_utf8_lossy(&buf[..n])
                .lines()
                .next()
                .unwrap_or("(nothing)")
                .to_owned();
            *codes.entry(line).or_insert(0) += 1;
        }
        record(
            out,
            json!({"scenario": "malformed", "case": "http nonsense", "answers": codes, "alive": srv.alive(), "log_bytes_added": srv.log_bytes() - before}),
        );
    }

    let text = srv.log_tail_from(log0);
    record(
        out,
        json!({"scenario": "malformed", "total_log_bytes_added": srv.log_bytes() - log0,
                       "panics_in_log": text.matches("panicked").count(),
                       "log_lines": text.lines().take(20).collect::<Vec<_>>(), "alive": srv.alive()}),
    );
    srv.stop().await;
    Ok(())
}

/// Malformed TLS handshakes are not to be logged: anyone can send them.
async fn tls(out: &Path) -> Result<()> {
    let mut srv = Srv::start(out, "tls", &["--tls-self-signed".to_owned()]).await?;
    let before = srv.log_bytes();
    let lines_before = srv.log_lines();
    let mut kinds = BTreeMap::new();
    for i in 0..3000 {
        let mut s = match client::tcp_from(attacker_ip(i % 200), srv.addr, None).await {
            Ok(s) => s,
            Err(_) => {
                *kinds.entry("refused").or_insert(0) += 1;
                continue;
            }
        };
        let bytes: Vec<u8> = match i % 5 {
            0 => b"GET / HTTP/1.1\r\n\r\n".to_vec(),
            1 => vec![0x16, 0x03, 0x01, 0x00, 0x05, 1, 2, 3, 4, 5],
            2 => {
                let mut v = vec![0x16, 0x03, 0x01, 0x40, 0x00];
                v.extend(std::iter::repeat_n(0xaa, 0x4000));
                v
            }
            3 => vec![0x15, 0x03, 0x03, 0x00, 0x02, 2, 40],
            _ => {
                let mut v = vec![0u8; 64];
                getrandom::fill(&mut v).unwrap();
                v
            }
        };
        let _ = s.write_all(&bytes).await;
        let mut buf = [0u8; 64];
        let _ = tokio::time::timeout(Duration::from_millis(200), s.read(&mut buf)).await;
        *kinds.entry("sent").or_insert(0) += 1;
    }
    tokio::time::sleep(Duration::from_secs(1)).await;
    let added = srv.log_bytes() - before;
    let lines = srv.log_lines() - lines_before;
    record(
        out,
        json!({"scenario": "tls", "handshakes": 3000, "kinds": kinds, "log_bytes_added": added, "log_lines_added": lines,
                       "sample": srv.log_tail_from(before).lines().take(5).collect::<Vec<_>>(), "alive": srv.alive()}),
    );
    srv.stop().await;
    Ok(())
}

// ---------------------------------------------------------------------------
// 5. Voice: in and out as fast as the budget allows

async fn voice_churn(out: &Path, minutes: u64) -> Result<()> {
    let mut srv = Srv::start(out, "voice", &[]).await?;
    let world = World::new(srv.addr, &srv.claim).await?;
    let lounge = world.lounge.clone();
    let t0 = Instant::now();
    let end = t0 + Duration::from_secs(minutes * 60);
    let timeline = Arc::new(std::sync::Mutex::new(Vec::<Value>::new()));

    // Two who stay, with real connections, rejoining when told to start over.
    let mut stayers = Vec::new();
    for i in 0..2 {
        let (_, c) = world
            .member(&format!("Stayer{i}"), attacker_ip(10 + i))
            .await?;
        let mut p = voice::VoicePeer::new(c).await?;
        let lounge = lounge.clone();
        let tl = timeline.clone();
        stayers.push(tokio::spawn(async move {
            let _ = p.join(&lounge).await;
            let mut seen = 0;
            let mut last_report = 0.0;
            while Instant::now() < end {
                if p.run(Duration::from_secs(1), t0).await.is_err() {
                    tl.lock().unwrap().push(json!({"t": t0.elapsed().as_secs_f64(), "who": i, "event": "ws closed"}));
                    break;
                }
                if p.closed.len() > seen {
                    seen = p.closed.len();
                    let (t, r, l) = p.closed[seen - 1].clone();
                    tl.lock().unwrap().push(json!({"t": t, "who": i, "event": "voice_closed", "reason": r, "lines": l}));
                    let _ = p.join(&lounge).await;
                }
                let t = t0.elapsed().as_secs_f64();
                if t - last_report >= 30.0 {
                    last_report = t;
                    tl.lock().unwrap().push(json!({"t": t, "who": i, "event": "lines", "lines": p.lines, "connected": p.connected, "offers": p.offers}));
                }
            }
            (p.closed.clone(), p.lines, p.offers)
        }));
    }
    // Let them connect.
    tokio::time::sleep(Duration::from_secs(3)).await;

    let mon = Monitor::start(srv.pid);
    let log_before = srv.log_bytes();
    let (_, c) = world.member("Churner", attacker_ip(1)).await?;
    let mut x = voice::VoicePeer::new(c).await?;
    let mut joins = 0u64;
    let mut refused = 0u64;
    let mut connected = 0u64;
    while Instant::now() < end {
        let errors_before = x.errors.len();
        x.join(&lounge).await?;
        // Up to three seconds for an answer and ICE.
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(3)
            && !x.connected
            && x.errors.len() == errors_before
        {
            x.run(Duration::from_millis(100), t0).await?;
        }
        if x.errors.len() > errors_before {
            refused += 1;
            x.run(Duration::from_millis(900), t0).await?;
            continue;
        }
        joins += 1;
        if x.connected {
            connected += 1;
        }
        x.leave().await?;
        x.run(Duration::from_millis(200), t0).await?;
    }
    let usage = mon.finish();
    let mut results = Vec::new();
    for s in stayers {
        let (closed, lines, offers) = s.await?;
        results.push(json!({"closed": closed.iter().map(|(t, r, l)| json!({"t": t, "reason": r, "lines": l})).collect::<Vec<_>>(),
                            "lines_at_end": lines, "offers": offers}));
    }
    let log_text = srv.log_tail_from(log_before);
    record(
        out,
        json!({
            "scenario": "voice", "minutes": minutes, "joins_accepted": joins, "joins_connected": connected, "joins_refused": refused,
            "stayers": results, "timeline": *timeline.lock().unwrap(),
            "server": {"rss_start_mb": usage.rss_start_mb, "rss_peak_mb": usage.rss_peak_mb, "rss_end_mb": usage.rss_end_mb,
                       "cpu_mean_pct": usage.cpu_mean_pct, "rss_curve": usage.rss_curve},
            "server_alive": srv.alive(), "log_bytes_added": srv.log_bytes() - log_before,
            "panics_in_log": log_text.matches("panicked").count(),
            "log_sample": log_text.lines().take(10).collect::<Vec<_>>(),
        }),
    );
    srv.stop().await;
    Ok(())
}
