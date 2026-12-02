//! SDP as the voice engine reads it (`voice.rs`, `Engine::join` and
//! `Peer::accept_answer`): an offer is parsed and accepted by an Rtc built
//! exactly as the server builds one; anything that parses as an answer is
//! applied to a pending offer the Rtc made itself.
//!
//! The server wraps both in `catch_unwind`, so a panic here costs the one
//! voice connection (and, with the panic hook, a log line), not the
//! process. A finding here is therefore "low" unless it hangs or grows.
#![no_main]

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use arbitrary::Arbitrary;
use libfuzzer_sys::fuzz_target;
use str0m::change::{SdpAnswer, SdpOffer};
use str0m::media::{Direction, MediaKind};
use str0m::{Candidate, Rtc};

#[derive(Arbitrary, Debug)]
enum Input {
    Offer(String),
    /// The fixture with line edits: reaches far deeper than raw text.
    Edited(Vec<schatter_fuzz::frames::SdpEdit>),
    Answer(String),
    EditedAnswer(Vec<schatter_fuzz::frames::SdpEdit>),
}

fn rtc() -> Rtc {
    static CERT: OnceLock<str0m::config::DtlsCert> = OnceLock::new();
    let cert = CERT.get_or_init(|| {
        let provider = str0m::crypto::from_feature_flags();
        let cert = provider.dtls_provider.generate_certificate().unwrap();
        provider.install_process_default();
        cert
    });
    let mut rtc = Rtc::builder()
        .set_dtls_cert(cert.clone())
        .set_ice_lite(true)
        .set_rtp_mode(true)
        .set_stats_interval(Some(Duration::from_secs(2)))
        .clear_codecs()
        .enable_opus(true, false)
        .enable_vp8(true)
        .enable_h264(true)
        .build(Instant::now());
    let addr = SocketAddr::new(Ipv4Addr::LOCALHOST.into(), 40000);
    rtc.add_local_candidate(Candidate::host(addr, "udp").unwrap());
    rtc
}

fn offer(sdp: &str) {
    let Ok(offer) = SdpOffer::from_sdp_string(sdp) else {
        return;
    };
    let mut rtc = rtc();
    if let Ok(answer) = rtc.sdp_api().accept_offer(offer) {
        // What the server sends back must parse again on the client side.
        let text = answer.to_sdp_string();
        SdpAnswer::from_sdp_string(&text).expect("our own answer parses");
    }
}

/// An answer to an offer the server makes when it adds tracks.
fn answer(sdp: &str) {
    let Ok(answer) = SdpAnswer::from_sdp_string(sdp) else {
        return;
    };
    let mut rtc = rtc();
    let Ok(offer) = SdpOffer::from_sdp_string(schatter_fuzz::frames::FIXTURE_OFFER) else {
        return;
    };
    if rtc.sdp_api().accept_offer(offer).is_err() {
        return;
    }
    let mut api = rtc.sdp_api();
    api.add_media(MediaKind::Video, Direction::SendOnly, None, None, None);
    let Some((_, pending)) = api.apply() else {
        return;
    };
    let _ = rtc.sdp_api().accept_answer(pending, answer);
}

fuzz_target!(|i: Input| match i {
    Input::Offer(s) => offer(&s),
    Input::Edited(edits) => offer(&schatter_fuzz::frames::edit_sdp(
        schatter_fuzz::frames::FIXTURE_OFFER,
        &edits
    )),
    Input::Answer(s) => answer(&s),
    Input::EditedAnswer(edits) => {
        // Turn the fixture into something shaped like an answer first.
        let base =
            schatter_fuzz::frames::FIXTURE_OFFER.replace("a=setup:actpass", "a=setup:active");
        answer(&schatter_fuzz::frames::edit_sdp(&base, &edits))
    }
});
