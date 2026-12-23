#![no_main]
use libfuzzer_sys::fuzz_target;
use schatter_fuzz_native::film::index;

// Bytes as a sound of the chat or a film, whichever container they look
// like (MP4, Matroska, Ogg, WAV, FLAC or MPEG audio): `index::read`, which
// makes an Ogg file smaller in place, so the samples are held to what is
// left of it.
fuzz_target!(|data: &[u8]| {
    let mut data = data.to_vec();
    if let Ok(i) = index::read(&mut data) {
        check(&i, data.len());
    }
});

/// What the reader promises of what it gives.
fn check(i: &index::Index, file: usize) {
    assert!((0..=index::MAX_DURATION_US).contains(&i.duration));
    let samples = i
        .video
        .iter()
        .flat_map(|v| &v.samples)
        .chain(i.audio.iter().flat_map(|a| &a.samples));
    for s in samples {
        assert!((0..=index::MAX_DURATION_US).contains(&s.at));
        assert!(
            s.offset
                .checked_add(s.size as usize)
                .is_some_and(|e| e <= file)
        );
    }
    if let Some(v) = &i.video {
        assert!(v.samples.len() <= index::MAX_SAMPLES);
        assert!(v.width <= index::MAX_SIDE && v.height <= index::MAX_SIDE);
    }
    if let Some(a) = &i.audio {
        assert!(a.samples.len() <= index::MAX_SAMPLES);
    }
}
