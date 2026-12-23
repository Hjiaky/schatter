//! The HTTP side (`web.rs`, `files.rs`): requests built from parts, sent
//! through the server's own router (`web::router`) of a server running in
//! this process. A real file is uploaded and attached at start, so that
//! downloads with a valid key reach `byte_range`, `content_disposition`
//! and the streaming body; uploads go against real tickets.
//!
//! Checks besides "no panic": a 206 carries a `Content-Range` that agrees
//! with its `Content-Length` and its body; a body is never longer than its
//! `Content-Length`; a request never takes longer than 10 s.
#![no_main]

use std::net::SocketAddr;
use std::sync::OnceLock;
use std::time::Duration;

use arbitrary::Arbitrary;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Method, Request};
use http_body_util::BodyExt;
use libfuzzer_sys::fuzz_target;
use schatter_fuzz::harness::{Client, Fixture, Verdict, Watchdog, id_of};
use schatter_server::auth;
use serde_json::json;
use sha2::Digest;
use tower::ServiceExt;

schatter_fuzz::fake_monotonic_clock!();

struct Http {
    fx: Fixture,
    router: axum::Router,
    hash: String,
    size: usize,
    owner: String,
    avatar: Option<String>,
}

#[derive(Arbitrary, Debug)]
enum Num {
    Dec(u64),
    Small(u8),
    Size(i8),
    Neg(i64),
    Text(String),
    Empty,
    Over,
}

impl Num {
    fn s(&self, size: usize) -> String {
        match self {
            Num::Dec(n) => n.to_string(),
            Num::Small(n) => n.to_string(),
            Num::Size(d) => (size as i64 + i64::from(*d)).to_string(),
            Num::Neg(n) => n.to_string(),
            Num::Text(t) => t.clone(),
            Num::Empty => String::new(),
            Num::Over => "18446744073709551616".into(),
        }
    }
}

#[derive(Arbitrary, Debug)]
enum Range {
    Bytes(Num, Num),
    Suffix(Num),
    From(Num),
    Many(Vec<(Num, Num)>),
    Raw(String),
}

impl Range {
    fn s(&self, size: usize) -> String {
        match self {
            Range::Bytes(a, b) => format!("bytes={}-{}", a.s(size), b.s(size)),
            Range::Suffix(n) => format!("bytes=-{}", n.s(size)),
            Range::From(n) => format!("bytes={}-", n.s(size)),
            Range::Many(l) => format!(
                "bytes={}",
                l.iter()
                    .take(16)
                    .map(|(a, b)| format!("{}-{}", a.s(size), b.s(size)))
                    .collect::<Vec<_>>()
                    .join(",")
            ),
            Range::Raw(s) => s.clone(),
        }
    }
}

#[derive(Arbitrary, Debug)]
enum Sel {
    Real,
    Raw(String),
}

#[derive(Arbitrary, Debug)]
enum Target {
    Download {
        hash: Sel,
        name: String,
        key: Sel,
        extra_query: Option<String>,
    },
    Avatar(Sel),
    File(Sel),
    Desktop(String),
    /// Against a ticket opened for this input, or any.
    Upload {
        ticket: Option<String>,
        at: Num,
        size: u16,
    },
    Info,
    Ws,
    Raw(String),
}

#[derive(Arbitrary, Debug)]
struct Input {
    method: u8,
    target: Target,
    range: Option<Range>,
    forwarded: Option<String>,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

static H: OnceLock<Http> = OnceLock::new();

fn setup() -> Http {
    let fx = Fixture::start(&[]);
    let router = schatter_server::web::router(fx.app.clone());
    // A PNG-headed file of 3000 bytes, uploaded and attached.
    let mut data = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x10\0\0\0\x10".to_vec();
    data.resize(3000, 7);
    let hash = hex::encode(sha2::Sha256::digest(&data));
    let size = data.len();
    let (avatar, ()) = fx.rt.block_on(async {
        let (mut owner, _) = fx.connect_both().await;
        let channel = fx.state.lock().unwrap().channels[0].clone();
        let url = begin(&mut owner, &channel, size, &hash).await.expect("a ticket");
        for (i, piece) in data.chunks(1000).enumerate() {
            let mut req = Request::put(format!("{url}?at={}", i * 1000))
                .body(Body::from(piece.to_vec()))
                .unwrap();
            // Every request is counted against its address (`web::counted`),
            // and one that has none is a 500: a connection brings it.
            req.extensions_mut()
                .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 4711))));
            let resp = router.clone().oneshot(req).await.unwrap();
            assert!(resp.status().is_success(), "{}", resp.status());
        }
        let meta = json!({"files": [{"h": hash, "n": "a b.png", "s": size, "m": "image/png"}]})
            .to_string();
        let id = auth::random_hex::<10>();
        let ts = schatter_fuzz::frames::now_ms();
        let sig = owner.sign(&auth::message_payload_v2(
            &fx.server_id,
            &channel,
            &id,
            ts,
            &meta,
            "",
        ));
        owner
            .send(
                &json!({"t": "send", "channel": channel, "id": id, "ts": ts,
                         "content": "", "meta": meta, "sig": sig})
                .to_string(),
            )
            .await;
        match owner.until(|v| v["t"] == "message" || v["t"] == "error").await {
            Verdict::Frame(v) => assert_eq!(v["t"], "message", "{v}"),
            Verdict::Closed => panic!("closed"),
        }
        // An avatar, for /api/avatar.
        use base64::Engine as _;
        let gif = b"GIF89a\x10\x00\x10\x00\x80\x00\x00\xff\xff\xff\x00\x00\x00,\x00\x00\x00\x00\x10\x00\x10\x00\x00\x02\x02D\x01\x00;";
        owner
            .send(
                &json!({"t": "set_avatar",
                        "data": base64::engine::general_purpose::STANDARD.encode(gif)})
                .to_string(),
            )
            .await;
        let avatar = match owner.until(|v| v["t"] == "member" || v["t"] == "error").await {
            Verdict::Frame(v) => v["member"]["avatar"].as_str().map(str::to_owned),
            Verdict::Closed => None,
        };
        (avatar, ())
    });
    let owner = id_of(&fx.owner);
    Http {
        fx,
        router,
        hash,
        size,
        owner,
        avatar,
    }
}

async fn begin(c: &mut Client, channel: &str, size: usize, hash: &str) -> Option<String> {
    let id = auth::random_hex::<10>();
    c.send(
        &json!({"t": "file_begin", "id": id, "channel": channel, "size": size, "sha256": hash})
            .to_string(),
    )
    .await;
    match c
        .until(|v| v["t"] == "file_ticket" || (v["t"] == "error" && v["ref"] == id.as_str()))
        .await
    {
        Verdict::Frame(v) => v["url"].as_str().map(str::to_owned),
        Verdict::Closed => None,
    }
}

fn enc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

async fn run(h: &Http, i: &Input) {
    const METHODS: &[&str] = &["GET", "PUT", "OPTIONS", "HEAD", "POST", "DELETE", "PATCH"];
    let method =
        Method::from_bytes(METHODS[usize::from(i.method) % METHODS.len()].as_bytes()).unwrap();
    let head = method == Method::HEAD;
    // A key lapses ten minutes after its member's last connection closed,
    // and every input moves the clock an hour: a fresh one each time.
    let fresh_key = h.fx.app.file_key(&h.owner);
    let pick = |s: &Sel, real: &str| match s {
        Sel::Real => real.to_owned(),
        Sel::Raw(r) => enc(r),
    };
    let uri = match &i.target {
        Target::Download {
            hash,
            name,
            key,
            extra_query,
        } => {
            let mut u = format!(
                "/f/{}/{}?k={}",
                pick(hash, &h.hash),
                enc(name),
                pick(key, &fresh_key)
            );
            if let Some(q) = extra_query {
                u.push('&');
                u.push_str(&enc(q));
            }
            u
        }
        Target::Avatar(s) => format!("/api/avatar/{}", pick(s, h.avatar.as_deref().unwrap_or(""))),
        Target::File(s) => format!("/api/file/{}", pick(s, &h.hash)),
        Target::Desktop(s) => format!("/desktop/{}", enc(s)),
        Target::Upload { ticket, at, size } => {
            let t = match ticket {
                Some(t) => enc(t),
                None => {
                    let (mut owner, _) = h.fx.connect_both().await;
                    let channel = h.fx.state.lock().unwrap().channels[0].clone();
                    let size = usize::from(*size).max(1);
                    let url = begin(&mut owner, &channel, size, &"ab".repeat(32)).await;
                    match url {
                        Some(u) => u.trim_start_matches("/api/upload/").to_owned(),
                        None => "none".into(),
                    }
                }
            };
            format!("/api/upload/{t}?at={}", enc(&at.s(usize::from(*size))))
        }
        Target::Info => "/api/info".into(),
        Target::Ws => "/ws".into(),
        Target::Raw(s) => s.clone(),
    };
    let Ok(mut builder) = Request::builder().method(method).uri_ok(&uri) else {
        return;
    };
    if let Some(r) = &i.range {
        builder = builder.header("range", r.s(h.size));
    }
    if let Some(f) = &i.forwarded {
        builder = builder.header("x-forwarded-for", f.as_str());
    }
    for (k, v) in i.headers.iter().take(16) {
        builder = builder.header(k.as_str(), v.as_str());
    }
    let Ok(mut req) = builder.body(Body::from(i.body.clone())) else {
        return;
    };
    req.extensions_mut()
        .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 4711))));
    let resp = h.router.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let headers = resp.headers().clone();
    let body = resp.into_body().collect().await.map(|b| b.to_bytes());
    let declared = headers
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok());
    // A HEAD response says how long the body would be and has none.
    if let (Ok(body), Some(len), false) = (&body, declared, head) {
        assert_eq!(
            body.len() as u64,
            len,
            "body and Content-Length differ for {uri}"
        );
    }
    if status.as_u16() == 206 {
        let cr = headers
            .get("content-range")
            .and_then(|v| v.to_str().ok())
            .expect("206 without Content-Range");
        let (span, total) = cr
            .strip_prefix("bytes ")
            .and_then(|r| r.split_once('/'))
            .expect("Content-Range form");
        let (a, b) = span.split_once('-').expect("Content-Range span");
        let (a, b, total): (u64, u64, u64) = (
            a.parse().unwrap(),
            b.parse().unwrap(),
            total.parse().unwrap(),
        );
        assert!(a <= b && b < total, "{cr}");
        assert_eq!(Some(b - a + 1), declared, "{cr}");
    }
}

trait UriOk {
    fn uri_ok(self, uri: &str) -> Result<Self, ()>
    where
        Self: Sized;
}

impl UriOk for axum::http::request::Builder {
    fn uri_ok(self, uri: &str) -> Result<Self, ()> {
        let parsed: axum::http::Uri = uri.parse().map_err(|_| ())?;
        Ok(self.uri(parsed))
    }
}

fuzz_target!(|i: Input| {
    let h = H.get_or_init(setup);
    schatter_fuzz::clock::advance(Duration::from_secs(3600));
    let what = schatter_fuzz::harness::describe(&i);
    let _w = Watchdog::new(Duration::from_secs(10), what);
    h.fx.rt.block_on(run(h, &i));
});
