//! Several monitors and a HiDPI screen, on X11: run by `./screens.sh`, on
//! Xorg with its dummy driver (real RandR, unlike Xvfb's).
//!
//! - The display is cut into two monitors (`xrandr --setmonitor`): sharing
//!   offers both and captures each at its own size and place.
//! - The program drawn at twice the scale (`GPUI_X11_SCALE_FACTOR=2`, as
//!   `Xft.dpi` 192 sets it): its button covers four times the pixels it
//!   covers at scale 1.

use std::process::{Command, Stdio};
use std::time::Duration;

use schatter_video::capture::{Capturer, Target, targets};

fn sh(program: &str, args: &[&str]) {
    let status = Command::new(program).args(args).status().expect(program);
    assert!(status.success(), "{program} {args:?}");
}

/// The screen, as `import` reads it.
fn screen() -> image::RgbaImage {
    let png = Command::new("import")
        .args(["-window", "root", "png:-"])
        .output()
        .expect("import");
    image::load_from_memory(&png.stdout).unwrap().to_rgba8()
}

/// The pixels of the welcome form's button, in the default theme's green
/// (once there is a name in the field):
/// they scale with the content, where the window's own size may be held
/// to the monitor.
fn drawn(shot: &image::RgbaImage) -> usize {
    shot.pixels()
        .filter(|p| {
            (55..=80).contains(&p[0]) && (85..=105).contains(&p[1]) && (40..=60).contains(&p[2])
        })
        .count()
}

#[test]
#[ignore = "needs Xorg with RandR, xsetroot and import: ./screens.sh"]
fn two_monitors_and_twice_the_scale() {
    // Two monitors side by side on a screen of 3200 × 2000.
    sh("xrandr", &["--fb", "3200x2000"]);
    let output = std::env::var("SCHATTER_OUTPUT").unwrap_or_else(|_| "DUMMY0".into());
    sh(
        "xrandr",
        &["--setmonitor", "left", "1600/400x2000/250+0+0", &output],
    );
    sh(
        "xrandr",
        &["--setmonitor", "right", "1600/400x2000/250+1600+0", "none"],
    );
    let monitors: Vec<Target> = targets()
        .into_iter()
        .filter(|t| matches!(t, Target::Monitor { .. }))
        .collect();
    println!("offered: {monitors:?}");
    assert_eq!(monitors.len(), 2, "{monitors:?}");
    sh("xsetroot", &["-solid", "#336699"]);
    let mut capturer = Capturer::new().unwrap();
    for monitor in &monitors {
        let Target::Monitor {
            x, width, height, ..
        } = monitor
        else {
            unreachable!()
        };
        capturer.aim(&monitor.key(), false).unwrap();
        let picture = capturer.grab().unwrap();
        println!(
            "{} at x={x}: {}x{}",
            monitor.key(),
            picture.width,
            picture.height
        );
        assert_eq!(
            (picture.width, picture.height),
            (u32::from(*width), u32::from(*height))
        );
        assert_eq!((picture.width, picture.height), (1600, 2000));
        let painted = picture
            .bgra
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| (p[2], p[1], p[0]) == (0x33, 0x66, 0x99))
            .count();
        assert!(painted * 10 >= (1600 * 2000) * 9);
    }
    sh("xrandr", &["--delmonitor", "left"]);
    sh("xrandr", &["--delmonitor", "right"]);

    // The program at scale 1, then 2: the first screen it shows.
    let mut covered = Vec::new();
    for scale in ["1", "2"] {
        sh("xsetroot", &["-solid", "#000000"]);
        let dir =
            std::env::temp_dir().join(format!("schatter-scale-{scale}-{}", std::process::id()));
        let mut program = Command::new(env!("CARGO_BIN_EXE_schatter-native"))
            .env("SCHATTER_NATIVE_DIR", &dir)
            .env("SCHATTER_AUDIO", "null")
            .env("GPUI_X11_SCALE_FACTOR", scale)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        // The button is faded until a name is typed, as on the web.
        std::thread::sleep(Duration::from_secs(6));
        sh("xdotool", &["type", "M"]);
        std::thread::sleep(Duration::from_secs(2));
        let shot = screen();
        let _ = program.kill();
        let _ = program.wait();
        let _ = std::fs::remove_dir_all(&dir);
        if let Ok(dir) = std::env::var("E2E_SHOTS") {
            let _ = shot.save(format!("{dir}/scale-{scale}.png"));
        }
        covered.push(drawn(&shot));
    }
    let ratio = covered[1] as f32 / covered[0].max(1) as f32;
    println!(
        "the button at scale 1: {} pixels, at 2: {} ({ratio:.2}×)",
        covered[0], covered[1]
    );
    assert!(covered[0] > 5_000, "no button at scale 1");
    assert!(
        (3.6..=4.4).contains(&ratio),
        "twice the scale covered {ratio:.2}× the pixels"
    );
}
