//! A camera shared from end to end, with the one that is drawn: looked at
//! first, encoded only once it may be seen, and what comes out decodes to
//! what went in.

use std::time::{Duration, Instant};

use schatter_share::{CAMERA, Codec, How, Options, Share, Trouble, cameras};
use schatter_video::{Decoder, Picture, Vp8Decoder};

fn pixel(p: &Picture, x: u32, y: u32) -> [u8; 3] {
    let at = ((y * p.width + x) * 4) as usize;
    [p.bgra[at], p.bgra[at + 1], p.bgra[at + 2]]
}

/// The mark the drawn camera has in its upper left corner, and nowhere else.
fn marked(p: &Picture) -> bool {
    let near = |a: [u8; 3]| {
        a.iter()
            .zip([60u8, 200, 240])
            .all(|(a, b)| a.abs_diff(b) < 25)
    };
    near(pixel(p, p.width / 10, p.height / 6)) && !near(pixel(p, p.width * 9 / 10, p.height / 6))
}

// One test: what it sets is the whole program's.
#[test]
fn a_camera_is_looked_at_first_and_then_shared() {
    // SAFETY: before any other thread of this program is started.
    unsafe { std::env::set_var("SCHATTER_CAMERA", "test") };
    let id = cameras().remove(0).id;
    let options = Options {
        target: format!("{CAMERA}{id}"),
        preview: Some((480, 270)),
        preview_every: Duration::from_millis(100),
        unseen: true,
        ..Options::default()
    };
    let mut how = How {
        fps: 15,
        max: (640, 360),
        bitrate: 500_000,
        motion: true,
        ..How::default()
    };
    let (share, taken) = Share::queued(options, how, 200).unwrap();
    let wait = Duration::from_secs(10);
    // Its picture is there, about ten times a second, and nothing is
    // encoded of it.
    let first = taken.previews.recv_timeout(wait).unwrap();
    assert_eq!((first.width, first.height), (480, 270));
    assert!(marked(&first));
    let began = Instant::now();
    for _ in 0..5 {
        taken.previews.recv_timeout(wait).unwrap();
    }
    assert!(
        began.elapsed() < Duration::from_secs(2),
        "{:?}",
        began.elapsed()
    );
    assert!(taken.pictures.try_recv().is_err());

    // Now it may be seen: from a whole picture on.
    share.seen();
    let mut decoder = Decoder::new().unwrap();
    for n in 0..5 {
        let coded = taken.pictures.recv_timeout(wait).unwrap();
        assert_eq!((coded.codec, coded.whole), (Codec::H264, n == 0));
        let picture = decoder.decode(&coded.frame).unwrap().unwrap();
        assert_eq!((picture.width, picture.height), (640, 360));
        assert!(marked(&picture));
    }
    // In the other codec, for a viewer who cannot show that one.
    how.codec = Codec::Vp8;
    share.set(how);
    let coded = loop {
        let coded = taken.pictures.recv_timeout(wait).unwrap();
        if coded.codec == Codec::Vp8 {
            break coded;
        }
    };
    assert!(coded.whole);
    let picture = Vp8Decoder::new().decode(&coded.frame).unwrap().unwrap();
    assert!(marked(&picture));
    drop(share);

    // One that is not there says so, and is not another in its place.
    // SAFETY: the share's thread reads nothing of the environment any more:
    // it is over once its queue is.
    while taken.pictures.recv_timeout(wait).is_ok() {}
    unsafe { std::env::set_var("SCHATTER_CAMERA", "") };
    let options = Options {
        target: format!("{CAMERA}no such camera"),
        ..Options::default()
    };
    let (_share, taken) = Share::queued(options, how, 1).unwrap();
    let why = taken.failed.recv_timeout(wait).unwrap();
    assert_eq!(Trouble::of(&why), Trouble::None, "{why}");
}
