//! A camera on Linux, driven against a stand-in for the kernel's driver
//! (`v4l2_stand_in.c`), and the drawn one. Each case is this test program
//! started again with the stand-in's `ioctl` in the place of the C
//! library's.
#![cfg(target_os = "linux")]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use schatter_video::Picture;
use schatter_video::camera::{Camera, Found, Trouble, Want, cameras};

const WANT: Want = Want {
    width: 640,
    height: 360,
    fps: 30,
};

fn built() -> Option<&'static Path> {
    static LIBRARY: OnceLock<Option<PathBuf>> = OnceLock::new();
    LIBRARY
        .get_or_init(|| {
            let library = Path::new(env!("CARGO_TARGET_TMPDIR")).join("v4l2_stand_in.so");
            let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/v4l2_stand_in.c");
            let compiled = Command::new("cc")
                .args(["-shared", "-fPIC", "-Wall", "-Werror", "-o"])
                .arg(&library)
                .arg(&source)
                .arg("-ldl")
                .output();
            match compiled {
                Ok(output) if output.status.success() => Some(library),
                Ok(output) if Path::new("/usr/include/linux/videodev2.h").exists() => panic!(
                    "the stand-in for a camera does not compile:\n{}",
                    String::from_utf8_lossy(&output.stderr)
                ),
                _ => {
                    println!("SKIPPED: no C compiler or no kernel headers; the stand-in for a camera was not built");
                    None
                }
            }
        })
        .as_deref()
}

/// Runs `case` with the stand-in behaving as `mode` says; what it wrote
/// down, or `None` where there is no stand-in.
fn run(case: &str, mode: &str) -> Option<String> {
    let library = built()?;
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("v4l2-{case}-{mode}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for node in ["video0", "video1", "videotape"] {
        std::fs::write(dir.join(node), b"").unwrap();
    }
    let log = dir.join("log");
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "inside", "--nocapture"])
        .env("LD_PRELOAD", library)
        .env("SCHATTER_V4L2_DIR", &dir)
        .env("V4L2_STAND_IN", mode)
        .env("V4L2_LOG", &log)
        .env(
            "V4L2_JPEG",
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/camera.jpg"),
        )
        .env("V4L2_CASE", case)
        .output()
        .unwrap();
    let said = std::fs::read_to_string(&log).unwrap_or_default();
    let out = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && out.contains("1 passed"),
        "{case} ({mode}):\n{out}\n{}\nthe stand-in:\n{said}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!said.contains("wrong:"), "{case} ({mode}):\n{said}");
    Some(said)
}

#[test]
fn a_camera_is_found_opened_read_and_let_go_of() {
    let Some(said) = run("films", "yuyv") else {
        return;
    };
    // The large size it offers is slower than anyone wants.
    assert!(
        said.contains("width 320") && said.contains("fps 30"),
        "{said}"
    );
    assert!(said.contains("off after"), "{said}");
}

#[test]
fn a_camera_that_sends_jpegs_is_read() {
    let Some(said) = run("films", "mjpg") else {
        return;
    };
    assert!(
        said.contains("width 32") && said.contains("off after"),
        "{said}"
    );
}

#[test]
fn pictures_that_are_broken_are_left_out() {
    let Some(said) = run("films", "damaged") else {
        return;
    };
    assert!(said.contains("off after"), "{said}");
}

#[test]
fn a_camera_that_is_taken_or_goes_away_says_so() {
    run("taken", "busy");
    run("goes", "unplugged");
}

#[test]
fn a_camera_opened_again_waits_for_the_one_before() {
    let Some(said) = run("again", "yuyv") else {
        return;
    };
    assert!(!said.contains("busy"), "{said}");
}

fn pixel(p: &Picture, x: u32, y: u32) -> [u8; 3] {
    let at = ((y * p.width + x) * 4) as usize;
    [p.bgra[at], p.bgra[at + 1], p.bgra[at + 2]]
}

/// Red on the left and blue on the right.
fn halves(p: &Picture) {
    assert_eq!(p.bgra.len(), (p.width * p.height * 4) as usize);
    let (left, right) = (
        pixel(p, p.width / 8, p.height / 2),
        pixel(p, p.width * 7 / 8, p.height / 2),
    );
    assert!(left[2] > 240 && left[0] < 15, "{left:?}");
    assert!(right[0] > 240 && right[2] < 15, "{right:?}");
}

/// What runs with the stand-in; started by the tests above.
#[test]
#[ignore = "started by the tests of this file, with the stand-in"]
fn inside() {
    let Ok(case) = std::env::var("V4L2_CASE") else {
        return;
    };
    let id = "usb-0000:00:14.0-1 Stand-in Camera";
    let there = [Found {
        id: id.into(),
        name: "Stand-in Camera".into(),
    }];
    match case.as_str() {
        "films" => {
            // Its second node, and what only looks like one, are not listed.
            assert_eq!(cameras(), there);
            let missing = Camera::open("another", WANT, &|| true)
                .map(|_| ())
                .unwrap_err();
            assert_eq!(Trouble::of(&missing), Trouble::None);
            for id in ["", id] {
                let mut camera = Camera::open(id, WANT, &|| true).unwrap();
                let (first, new) = camera.look().unwrap();
                halves(first);
                assert!(new, "the first picture is new");
                let mut news = 0;
                for _ in 0..12 {
                    let (picture, new) = camera.look().unwrap();
                    halves(picture);
                    news += u32::from(new);
                }
                assert!(
                    (2..12).contains(&news),
                    "{news} of 12 looks found something"
                );
            }
        }
        "taken" => {
            assert_eq!(cameras(), there);
            let why = Camera::open("", WANT, &|| true).map(|_| ()).unwrap_err();
            assert_eq!(Trouble::of(&why), Trouble::Busy, "{why}");
        }
        "goes" => {
            let mut camera = Camera::open(id, WANT, &|| true).unwrap();
            let end = Instant::now() + Duration::from_secs(5);
            let why = loop {
                match camera.look() {
                    Ok((picture, _)) => halves(picture),
                    Err(why) => break why,
                }
                assert!(Instant::now() < end, "it goes on without its camera");
            };
            assert_eq!(Trouble::of(&why), Trouble::Lost, "{why}");
        }
        // As the settings do it: the one before was told to stop, and is
        // let go of on its own thread a moment later.
        "again" => {
            for n in 0..10 {
                let mut before = Camera::open(id, WANT, &|| true).unwrap();
                before.look().unwrap();
                let lets_go = std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(20 + n * 10));
                    drop(before);
                });
                let mut camera = Camera::open(id, WANT, &|| true).expect("the same camera again");
                halves(camera.look().unwrap().0);
                lets_go.join().unwrap();
            }
            // One that nobody waits for any more is not opened, and whoever
            // else has it is still told as it is.
            let held = Camera::open(id, WANT, &|| true).unwrap();
            let since = Instant::now();
            let wanted = || since.elapsed() < Duration::from_millis(200);
            assert!(Camera::open(id, WANT, &wanted).is_err());
            assert!(since.elapsed() < Duration::from_secs(1));
            drop(held);
        }
        other => panic!("no case {other}"),
    }
}
