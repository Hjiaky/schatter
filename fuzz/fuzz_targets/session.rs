//! The whole WebSocket protocol, after login: a script of frames from the
//! owner and from a member of a real server running in this process,
//! shaped like every `ClientMsg` (and every `Action` inside `act`) but
//! filled with hostile values and, unless the script says otherwise,
//! signed correctly. Reaches `proto.rs` (deserializing), every handler in
//! `ws.rs` (with `check_meta`, `check_eph_meta`, `check_file`,
//! `check_image`, `is_emoji`, `clean_name` ...), `tables.rs`,
//! `ephemeral.rs`, `cases.rs`, `db.rs` and, through `voice_join` and
//! `voice_sdp`, the SDP handling in `voice.rs`.
//!
//! What counts as a finding: any panic anywhere in the process (the
//! libFuzzer panic hook aborts even on one tokio would have caught), a
//! script that does not finish in 20 s, a frame from the server that is
//! not JSON, and an error text or ref longer than the server's own limits.
#![no_main]

use std::sync::OnceLock;
use std::time::Duration;

use arbitrary::Arbitrary;
use libfuzzer_sys::fuzz_target;
use schatter_fuzz::frames::{Ctx, Frame, Tweak};
use schatter_fuzz::harness::{Client, Fixture, Verdict, Watchdog, id_of};
use serde_json::Value;

schatter_fuzz::fake_monotonic_clock!();

#[derive(Arbitrary, Debug)]
struct Op {
    member: bool,
    frame: Frame,
    tweak: Option<Tweak>,
}

/// Frames per input: within the burst of the request budget (60), so that
/// no input waits for it.
const MAX_OPS: usize = 40;

static FIX: OnceLock<Fixture> = OnceLock::new();
static SENTINEL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn check(v: &Value) {
    if v["t"] == "error" {
        let message = v["message"].as_str().unwrap_or("");
        // MAX_ERROR_LEN (300) and the ellipsis.
        assert!(
            message.len() <= 303,
            "an error text of {} bytes",
            message.len()
        );
        if let Some(r) = v["ref"].as_str() {
            assert!(r.len() <= 64, "an error ref of {} bytes", r.len());
        }
    }
}

/// Sends a request that always ends in an error naming it, and reads until
/// it does: everything sent before has then been dealt with.
async fn settle(c: &mut Client) {
    let n = SENTINEL.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let id = format!("zzsentinel{n:010}");
    let frame = serde_json::json!({
        "t": "file_begin", "id": id, "channel": "zznochannel", "size": 1,
        "sha256": "0".repeat(64),
    });
    if !c.send(&frame.to_string()).await {
        return;
    }
    let _ = c
        .until(|v| {
            check(v);
            v["t"] == "error" && v["ref"] == id.as_str()
        })
        .await;
}

async fn run(fx: &Fixture, ops: &[Op]) {
    let (mut owner, mut member) = fx.connect_both().await;
    let (channels, voice, mut msgs, users) = {
        let st = fx.state.lock().unwrap();
        (
            st.channels.clone(),
            st.voice.clone(),
            st.msgs.clone(),
            vec![id_of(&fx.owner), id_of(&st.member), st.stranger.clone()],
        )
    };
    for op in ops.iter().take(MAX_OPS) {
        let c = match (&mut member, op.member) {
            (Some(m), true) => m,
            _ => &mut owner,
        };
        let me = c.id.clone();
        let sdp = c.server_sdp.clone();
        let ctx = Ctx {
            server_id: &fx.server_id,
            key: &c.key,
            me: &me,
            users: &users,
            channels: &channels,
            voice: &voice,
            msgs: &msgs,
            server_sdp: sdp.as_deref(),
        };
        let text = op.frame.render(&ctx, &op.tweak);
        if let Some(id) = op.frame.created_id(&ctx)
            && msgs.len() < 64
        {
            msgs.push(id);
        }
        // Tungstenite refuses to send more than the server would read; the
        // server's own limit is checked by the server, not here.
        if text.len() > 2 * 1024 * 1024 {
            continue;
        }
        c.send(&text).await;
        // The voice engine answers on its own time: wait for it, so that
        // what follows (an answer to its offer, a screen share) meets a
        // joined session instead of a connection about to hang up.
        if matches!(
            op.frame,
            // Only what is always answered: an answer to nothing and a
            // watch of nobody are, rightly, met with silence.
            Frame::VoiceJoin(..) | Frame::ScreenStart(..)
        ) {
            let _ = tokio::time::timeout(
                Duration::from_secs(1),
                c.until(|v| {
                    check(v);
                    matches!(
                        v["t"].as_str(),
                        Some("voice_answer" | "voice_offer" | "voice_closed" | "error")
                    )
                }),
            )
            .await;
        }
    }
    settle(&mut owner).await;
    if let Some(m) = &mut member {
        settle(m).await;
    }
    fx.state.lock().unwrap().msgs = msgs;
    let _ = owner.ws.close(None).await;
    if let Some(mut m) = member {
        let _ = m.ws.close(None).await;
    }
    let _ = Verdict::Closed;
}

/// Ops one after the other until the bytes run out (`Vec::arbitrary`
/// stops early on most inputs).
fn decode(data: &[u8]) -> Vec<Op> {
    let mut u = arbitrary::Unstructured::new(data);
    let mut ops = Vec::new();
    while !u.is_empty() && ops.len() < MAX_OPS {
        match Op::arbitrary(&mut u) {
            Ok(op) => ops.push(op),
            Err(_) => break,
        }
    }
    ops
}

fuzz_target!(|data: &[u8]| {
    let ops = decode(data);
    if schatter_fuzz::harness::tracing() {
        eprintln!("{ops:#?}");
    }
    let fx = FIX.get_or_init(|| Fixture::start(&[]));
    // Every budget is full again; see `clock`.
    schatter_fuzz::clock::advance(Duration::from_secs(3600));
    let what = schatter_fuzz::harness::describe(&ops);
    let _watchdog = Watchdog::new(Duration::from_secs(20), what);
    fx.rt.block_on(run(fx, &ops));
});
