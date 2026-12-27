//! Voice signalling as a server does it: an answer to the join offer, then
//! offers, datagrams on the socket and time passing, in any order. The
//! input is split at "\n%%\n": the first part is the answer, each later one
//! starts with `O` (an offer, with a screen slot if the next byte is `S`, a
//! camera's if the one after is `C`),
//! `R` (a datagram from the server's address), `N` (one from anyone) or `T`
//! (time). Nothing panics through the guard; `poll` comes to rest; a call
//! that refuses something says once that it ended.
#![no_main]

use std::net::SocketAddr;
use std::sync::Once;
use std::time::{Duration, Instant};

use libfuzzer_sys::fuzz_target;
use schatter_core::voice::{Output, Voice, VoiceEvent};
use schatter_core::wire::{CameraSlots, ScreenSlots};
use schatter_fuzz_core::violated;

fn local() -> SocketAddr {
    "127.0.0.1:40000".parse().unwrap()
}

/// Runs the connection until it rests; whether it ended meanwhile.
fn drain(voice: &mut Voice, ended: &mut u32) {
    for _ in 0..10_000 {
        match voice.poll() {
            Output::Wait(_) => return,
            Output::Event(VoiceEvent::Closed(why)) => {
                *ended += 1;
                if why.len() > 210 {
                    violated("voice_reason_long", || format!("a reason of {} bytes", why.len()));
                }
            }
            _ => {}
        }
    }
    violated("voice_poll_hang", || "poll never came to rest".into());
}

fuzz_target!(|data: &[u8]| {
    static QUIET: Once = Once::new();
    QUIET.call_once(|| {
        // The voice engine's panics are caught by the core's guard and end
        // the call, by design; libFuzzer's hook would abort on them first.
        // Panics the guard does not catch still abort: `fuzz_target!`
        // catches the unwind and aborts.
        std::panic::set_hook(Box::new(|_| {}));
    });
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let mut parts = text.split("\n%%\n");
    let answer = parts.next().unwrap_or("");
    let start = Instant::now();
    let mut now = start;
    let Ok(mut voice) = Voice::new(local(), now) else {
        return;
    };
    let Ok(_offer) = voice.join_offer() else {
        violated("voice_join", || "no join offer".into());
        return;
    };
    let mut ended = 0;
    let mut refused = voice.answer(answer).is_err();
    drain(&mut voice, &mut ended);
    for part in parts.take(32) {
        let (kind, rest) = part.split_at(part.len().min(1));
        match kind {
            "O" => {
                let (slots, sdp) = match rest.strip_prefix('S') {
                    Some(sdp) => (
                        Some(ScreenSlots {
                            video: "1".into(),
                            audio: Some("2".into()),
                        }),
                        sdp,
                    ),
                    None => (None, rest),
                };
                let (camera, sdp) = match sdp.strip_prefix('C') {
                    Some(sdp) => (Some(CameraSlots { video: "3".into() }), sdp),
                    None => (None, sdp),
                };
                refused |= voice
                    .offer(sdp, slots.as_ref(), camera.as_ref())
                    .is_err();
            }
            "R" => voice.receive(now, "127.0.0.1:50000".parse().unwrap(), rest.as_bytes()),
            "N" => voice.receive(now, "203.0.113.9:9".parse().unwrap(), rest.as_bytes()),
            "T" => {
                now += Duration::from_millis(rest.len() as u64 * 100);
                voice.tick(now);
            }
            _ => {}
        }
        drain(&mut voice, &mut ended);
    }
    if refused && ended != 1 {
        violated("voice_end_once", || format!("refused, and ended {ended} times"));
    }
    if ended > 1 {
        violated("voice_end_once", || format!("ended {ended} times"));
    }
    voice.close();
    drain(&mut voice, &mut ended);
});
