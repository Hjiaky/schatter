//! `media.rs`: the sniffing of avatars, cards, sounds and uploads, which
//! reads the first bytes a client sends as a file.
#![no_main]

use libfuzzer_sys::fuzz_target;
use schatter_server::media;

fuzz_target!(|data: &[u8]| {
    let audio = media::audio(data);
    let probed = media::probe(data);
    let (mime, inline) = media::kind(data);
    assert_eq!(media::inline(mime), inline);
    // What `probe` measures, `kind` must call the same.
    if let Some((m, _, _)) = probed {
        assert_eq!(m, mime);
        assert!(inline);
    }
    if let Some(a) = audio {
        assert!(a.starts_with("audio/"));
    }
    // The upload path looks at a head of at most 64 bytes.
    let head = &data[..data.len().min(64)];
    let _ = media::kind(head);
});
