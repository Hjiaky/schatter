//! A camera shared from end to end, with the one that is drawn: looked at
//! first, encoded only once it may be seen, and what comes out decodes to
//! what went in.

use std::time::{Duration, Instant};

use std::sync::{Arc, Mutex};

use schatter_share::{CAMERA, Codec, How, Options, Second, Share, Small, Taker, Trouble, cameras};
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

/// What a share made: the size and moment of each picture of either size,
/// and whether it was a whole one.
#[derive(Default)]
struct Made {
    large: Vec<(Instant, Codec, Vec<u8>)>,
    small: Vec<(Instant, Codec, Vec<u8>)>,
    bytes: u64,
}

struct Keeps(Arc<Mutex<Made>>);

impl Taker for Keeps {
    fn picture(&mut self, codec: Codec, frame: Vec<u8>, _whole: bool) {
        let now = Instant::now();
        self.0.lock().unwrap().large.push((now, codec, frame));
    }
    fn small_picture(&mut self, codec: Codec, frame: Vec<u8>) {
        let now = Instant::now();
        self.0.lock().unwrap().small.push((now, codec, frame));
    }
    fn second(&mut self, did: Second) {
        self.0.lock().unwrap().bytes += did.bytes;
    }
    fn failed(&mut self, why: String) {
        panic!("{why}");
    }
}

/// A small one beside the large one, then alone, then none: each decodes on
/// its own, begins with a whole picture, and is made only while it is asked
/// for.
fn in_two_sizes(id: &str) {
    let options = Options {
        target: format!("{CAMERA}{id}"),
        ..Options::default()
    };
    let small = Small {
        lines: Some(90),
        fps: 10,
        bitrate: 100_000,
    };
    let mut how = How {
        fps: 20,
        max: (640, 360),
        bitrate: 500_000,
        motion: true,
        small: Some(small),
        ..How::default()
    };
    let made = Arc::new(Mutex::new(Made::default()));
    let share = Share::start(options, how, Keeps(made.clone()), |_| {}).unwrap();
    let run = |ms| {
        std::thread::sleep(Duration::from_millis(ms));
        std::mem::take(&mut *made.lock().unwrap())
    };
    let sizes = |frames: &[(Instant, Codec, Vec<u8>)]| -> Vec<(u32, u32)> {
        let mut decoder = Decoder::new().unwrap();
        let pictures = frames.iter().map(|(_, _, f)| decoder.decode(f).unwrap());
        let pictures: Vec<Picture> = pictures.flatten().collect();
        assert!(pictures.iter().all(marked));
        pictures.iter().map(|p| (p.width, p.height)).collect()
    };
    let both = run(2500);
    let (large, little) = (sizes(&both.large), sizes(&both.small));
    assert!(!large.is_empty() && large.iter().all(|s| *s == (640, 360)));
    assert!(!little.is_empty() && little.iter().all(|s| *s == (160, 90)));
    assert!(
        little.len() * 3 < large.len() * 2,
        "{} small of {}",
        little.len(),
        large.len()
    );
    assert!(both.bytes > 0);

    // Nobody looks at the large one any more.
    how.large = false;
    share.set(how);
    run(300);
    share.whole_small_picture();
    let alone = run(1500);
    assert!(alone.large.is_empty() && alone.small.len() >= 8);
    let whole = |(_, codec, f): &&(Instant, Codec, Vec<u8>)| codec.is_whole(f);
    assert_eq!(alone.small.iter().filter(whole).count(), 1);
    assert!(
        alone.small.len() <= 20,
        "{} at ten a second",
        alone.small.len()
    );

    // More is asked of the camera than it gives: the small one has its lines
    // all the same, and is no small part of what never was.
    (how.large, how.max) = (true, (3840, 2160));
    share.set(how);
    run(400);
    share.whole_small_picture();
    let little = sizes(&run(1500).small);
    assert!(
        !little.is_empty() && little.iter().all(|s| *s == (160, 90)),
        "{little:?}"
    );
    how.max = (640, 360);

    // And at the small one: the large one begins anew.
    (how.large, how.small) = (true, None);
    share.set(how);
    run(200);
    share.whole_picture();
    let after = run(1200);
    assert!(after.small.is_empty() && after.large.len() >= 8);
    drop(share);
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
    in_two_sizes(&id);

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
