//! Writes the seed corpora: the frames of `core/tests/damaged.rs` for
//! `frame_parse`, and an honest exchange of session descriptions for
//! `voice_sdp`. `cargo run --example seeds` from `fuzz-core/`.

use std::time::Instant;

use schatter_core::voice::Voice;
use str0m::change::SdpOffer;
use str0m::{Candidate, Rtc};

fn write(target: &str, name: &str, data: &[u8]) {
    let dir = format!("corpus/{target}");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(format!("{dir}/{name}"), data).unwrap();
}

fn main() {
    for (n, frame) in schatter_fuzz_core::seeds::frames().iter().enumerate() {
        write("frame_parse", &format!("seed-{n:02}"), frame.as_bytes());
    }
    str0m::crypto::from_feature_flags().install_process_default();
    let mut voice = Voice::new("127.0.0.1:40000".parse().unwrap(), Instant::now()).unwrap();
    let offer = voice.join_offer().unwrap();
    let mut server = Rtc::builder()
        .set_ice_lite(true)
        .set_rtp_mode(true)
        .clear_codecs()
        .enable_opus(true, false)
        .enable_vp8(true)
        .enable_h264(true)
        .build(Instant::now());
    server.add_local_candidate(Candidate::host("127.0.0.1:50000".parse().unwrap(), "udp").unwrap());
    let answer = server
        .sdp_api()
        .accept_offer(SdpOffer::from_sdp_string(&offer).unwrap())
        .unwrap();
    let mut change = server.sdp_api();
    use str0m::media::{Direction, MediaKind};
    change.add_media(MediaKind::Audio, Direction::SendOnly, Some("ab".repeat(32)), None, None);
    change.add_media(MediaKind::Video, Direction::RecvOnly, None, None, None);
    let (next, _pending) = change.apply().unwrap();
    let answer = answer.to_sdp_string();
    let next = next.to_sdp_string();
    write("voice_sdp", "answer", answer.as_bytes());
    write("voice_sdp", "answer-offer", format!("{answer}\n%%\nO{next}").as_bytes());
    write("voice_sdp", "answer-offer-screen", format!("{answer}\n%%\nOS{next}\n%%\nT1\n%%\nRxx\n%%\nOS{next}").as_bytes());
    write("voice_sdp", "offer-first", format!("x\n%%\nO{next}").as_bytes());
    // Addresses and identity files.
    for (n, a) in ["https://example.org", "http://[::1]:8080/x", "wss://a.b:443", "example.org:7",
        r#"{"type":"schatter-identity","v":2,"name":"Mo","pub":"","kdf":{"alg":"argon2id","m":65536,"t":3,"p":1,"salt":"000102030405060708090a0b0c0d0e0f"},"nonce":"000102030405060708090a0b0c0d0e0f1011121314151617","box":"000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f202122232425262728292a2b2c2d2e2f"}"#,
        r#"{"type":"schatter-identity","v":1,"secret":"0101010101010101010101010101010101010101010101010101010101010101","name":"Mo"}"#]
        .iter().enumerate()
    {
        write("address_identity", &format!("seed-{n}"), a.as_bytes());
    }
}
