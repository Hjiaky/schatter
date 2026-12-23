//! Several monitors and a HiDPI screen, on X11: run by `./screens.sh`, on
//! Xorg with its dummy driver (real RandR, unlike Xvfb's).
//!
//! - The display is cut into two monitors (`xrandr --setmonitor`): sharing
//!   offers both and captures each at its own size and place.
//! - The program at 1.5 and twice the scale, set as a desktop sets it on
//!   X11: `Xft.dpi` in the resource database (`xrdb`; Rune's winit reads
//!   it, after `WINIT_X11_SCALE_FACTOR` and XSETTINGS, before RandR's
//!   sizes). Its button covers the square of the scale in pixels, its
//!   text is drawn at that density and not enlarged, a click lands where
//!   the button is drawn, the zoom a person chooses multiplies with the
//!   scale, and a capture of its window is in device pixels.
//!
//! Not here: a window moved between monitors of other scales. Xorg's dummy
//! has one output (one CRTC, which is what winit counts as a monitor), and
//! on X11 one `Xft.dpi` holds for the whole desktop, read at the start. A
//! scale the desktop changes while the program runs (XSETTINGS) Rune's
//! winit does not follow: the window is made twice as large, the content
//! stays at the old scale until the window is moved, and then a click
//! misses what is drawn (`docs/ARCHITECTURE.md`, "Known gaps").

use std::process::{Command, Stdio};
use std::time::Duration;

use schatter_video::capture::{Capturer, Target, targets};

/// The button's colour in the default theme, as drawn (the accent, once
/// there is a name in the field: until then it is faded, as on the web).
const BUTTON: [u8; 3] = [0xA3, 0xB8, 0x8F];
/// And in the light one, which the program takes where the desktop asks
/// for light (the theme follows the system until one is chosen).
const BUTTON_LIGHT: [u8; 3] = [0x47, 0x62, 0x31];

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

fn distance(p: &image::Rgba<u8>, c: [u8; 3]) -> u32 {
    (0..3).map(|i| u32::from(p[i].abs_diff(c[i]))).sum()
}

/// The welcome form's button, as drawn: how many pixels it covers and
/// where (left, top, right, bottom). Its pixels scale with the content,
/// where the window's own size may be held to the monitor.
#[derive(Debug, Clone, Copy)]
struct Button {
    pixels: usize,
    rect: (u32, u32, u32, u32),
}

impl Button {
    /// The button is the tallest block of rows that its colour fills
    /// most of: not the logo, nor the ring of the field (which has its
    /// colour while it has the keys), which are thin.
    fn find(shot: &image::RgbaImage) -> Option<Button> {
        let lit = |x: u32, y: u32| {
            let pixel = shot.get_pixel(x, y);
            distance(pixel, BUTTON) <= 12 || distance(pixel, BUTTON_LIGHT) <= 12
        };
        // Each row: how many pixels have the colour, from where to where.
        let rows: Vec<(u32, u32, u32)> = (0..shot.height())
            .map(|y| {
                let (mut n, mut from, mut to) = (0, u32::MAX, 0);
                for x in (0..shot.width()).filter(|x| lit(*x, y)) {
                    n += 1;
                    from = from.min(x);
                    to = x;
                }
                (n, from, to)
            })
            .collect();
        let most = rows.iter().map(|r| r.0).max()?;
        if most < 100 {
            return None;
        }
        let full = |y: usize| rows[y].0 >= most / 2;
        let (mut tallest, mut y) = ((0, 0), 0);
        while y < rows.len() {
            if full(y) {
                let top = y;
                while y < rows.len() && full(y) {
                    y += 1;
                }
                if y - top > tallest.1 - tallest.0 {
                    tallest = (top, y);
                }
            }
            y += 1;
        }
        let band = &rows[tallest.0..tallest.1];
        let pixels: u32 = band.iter().map(|r| r.0).sum();
        let rect = (
            band.iter().map(|r| r.1).min()?,
            tallest.0 as u32,
            band.iter().map(|r| r.2).max()?,
            tallest.1 as u32 - 1,
        );
        (pixels > 1000).then_some(Button {
            pixels: pixels as usize,
            rect,
        })
    }

    fn height(&self) -> u32 {
        self.rect.3 - self.rect.1 + 1
    }

    /// Of the pixels of its label: the share that are partly covered (the
    /// edges of the letters) among all the label covers. Drawn at a
    /// greater density, the letters' edges stay a pixel wide while the
    /// letters grow: the share falls with the scale. An enlarged picture
    /// of the letters keeps the share it had.
    fn soft(&self, shot: &image::RgbaImage) -> f32 {
        let (l, t, r, b) = self.rect;
        // Inside the rounded corners.
        let inset = self.height() / 4;
        let mut most = 0;
        let mut seen = Vec::new();
        for y in t + inset..=b - inset {
            for x in l + inset..=r - inset {
                let d = distance(shot.get_pixel(x, y), BUTTON);
                most = most.max(d);
                seen.push(d);
            }
        }
        let label: Vec<u32> = seen.into_iter().filter(|d| *d * 8 > most).collect();
        let full = label.iter().filter(|d| **d * 10 >= most * 7).count();
        (label.len() - full) as f32 / label.len().max(1) as f32
    }
}

/// The resource database says `dpi`, as a desktop's settings write it.
fn set_dpi(dpi: u32) {
    let mut xrdb = Command::new("xrdb")
        .arg("-merge")
        .stdin(Stdio::piped())
        .spawn()
        .expect("xrdb");
    use std::io::Write;
    xrdb.stdin
        .take()
        .unwrap()
        .write_all(format!("Xft.dpi: {dpi}\n").as_bytes())
        .unwrap();
    assert!(xrdb.wait().unwrap().success());
}

/// The program on its first screen, a name typed so that its button is
/// lit.
struct Program {
    child: std::process::Child,
    dir: std::path::PathBuf,
}

impl Program {
    fn start(name: &str) -> Program {
        sh("xsetroot", &["-solid", "#000000"]);
        let dir = std::env::temp_dir().join(format!("schatter-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let child = Command::new(env!("CARGO_BIN_EXE_schatter-native"))
            .env("SCHATTER_NATIVE_DIR", &dir)
            .env("SCHATTER_AUDIO", "null")
            .env_remove("WINIT_X11_SCALE_FACTOR")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        std::thread::sleep(Duration::from_secs(6));
        sh("xdotool", &["type", "M"]);
        std::thread::sleep(Duration::from_secs(2));
        Program { child, dir }
    }

    /// The screen, and the button on it.
    fn shot(&self, name: &str) -> (image::RgbaImage, Option<Button>) {
        let shot = screen();
        if let Ok(dir) = std::env::var("E2E_SHOTS") {
            let _ = shot.save(format!("{dir}/{name}.png"));
        }
        let button = Button::find(&shot);
        println!("{name}: {button:?}");
        (shot, button)
    }

    fn click(&self, x: u32, y: u32) {
        sh(
            "xdotool",
            &["mousemove", &x.to_string(), &y.to_string(), "click", "1"],
        );
        std::thread::sleep(Duration::from_secs(2));
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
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

    // The program at scale 1, 1.5 and 2: the first screen it shows.
    let mut at: Vec<(f32, Button, f32)> = Vec::new();
    for scale in [1.0f32, 1.5, 2.0] {
        set_dpi((96.0 * scale) as u32);
        let program = Program::start(&format!("scale-{scale}"));
        let name = format!("scale-{scale}");
        let (shot, button) = program.shot(&name);
        let button = button.unwrap_or_else(|| panic!("no button at scale {scale}"));
        let soft = button.soft(&shot);
        println!("  its label's edges: {:.1} % of it", soft * 100.0);
        at.push((scale, button, soft));

        if scale == 2.0 {
            // The zoom a person chooses (Ctrl+= twice: 1.2 times) on top.
            sh("xdotool", &["key", "ctrl+equal", "ctrl+equal"]);
            std::thread::sleep(Duration::from_secs(2));
            let (_, zoomed) = program.shot("scale-2-zoomed");
            let zoomed = zoomed.expect("the button, zoomed");
            let ratio = zoomed.pixels as f32 / button.pixels as f32;
            println!("  zoomed 1.2 times at scale 2: {ratio:.2}× the pixels");
            assert!((1.3..=1.6).contains(&ratio), "zoom times scale: {ratio:.2}");
            sh("xdotool", &["key", "ctrl+0"]);
            std::thread::sleep(Duration::from_secs(2));

            // A capture of its window is of its device pixels, the button
            // in it as large as on the screen.
            let window = targets()
                .into_iter()
                .find(|t| matches!(t, Target::Window { title, .. } if title == "Schatter"))
                .expect("its window is offered");
            let mut capturer = Capturer::new().unwrap();
            capturer.aim(&window.key(), false).unwrap();
            let picture = capturer.grab().unwrap();
            let geometry = String::from_utf8(
                Command::new("xdotool")
                    .args(["search", "--name", "^Schatter$", "getwindowgeometry"])
                    .output()
                    .unwrap()
                    .stdout,
            )
            .unwrap();
            println!(
                "  its window captured: {}x{} ({})",
                picture.width,
                picture.height,
                geometry.trim().replace('\n', " ")
            );
            assert!(geometry.contains(&format!("Geometry: {}x{}", picture.width, picture.height)));
            let mut rgba = image::RgbaImage::new(picture.width, picture.height);
            for (to, from) in rgba.pixels_mut().zip(picture.bgra.as_chunks::<4>().0) {
                *to = image::Rgba([from[2], from[1], from[0], 255]);
            }
            if let Ok(dir) = std::env::var("E2E_SHOTS") {
                let _ = rgba.save(format!("{dir}/scale-2-captured.png"));
            }
            let captured = Button::find(&rgba).expect("the button, captured");
            let ratio = captured.pixels as f32 / button.pixels as f32;
            assert!(
                (0.95..=1.05).contains(&ratio),
                "the button captured: {ratio:.2}×"
            );
        }

        // A click lands where the button is drawn: just below it, nothing;
        // just inside its far corner, it is pressed and the form goes.
        let (_, _, right, bottom) = button.rect;
        let inset = (button.height() / 4).max(3);
        program.click(right - 2 * inset, bottom + inset);
        let (_, still) = program.shot(&format!("{name}-missed"));
        assert!(
            still.is_some_and(|b| b.rect == button.rect),
            "a click beside the button at scale {scale} pressed it"
        );
        program.click(right - 2 * inset, bottom - inset);
        let (_, after) = program.shot(&format!("{name}-pressed"));
        assert!(
            after.is_none_or(|b| b.rect != button.rect),
            "a click on the button at scale {scale} missed it"
        );
    }
    let (_, one, soft_one) = at[0];
    assert!(one.pixels > 5_000, "no button at scale 1");
    for &(scale, button, soft) in &at[1..] {
        let ratio = button.pixels as f32 / one.pixels as f32;
        let tall = button.height() as f32 / one.height() as f32;
        println!(
            "at {scale}: {ratio:.2}× the pixels, {tall:.2}× as tall, label's edges {:.0} % of those at 1",
            soft / soft_one * 100.0
        );
        assert!(
            (ratio / (scale * scale) - 1.0).abs() < 0.1,
            "{scale} times the scale covered {ratio:.2}× the pixels"
        );
        assert!(
            (tall / scale - 1.0).abs() < 0.1,
            "{tall:.2}× as tall at {scale}"
        );
        // Sharp: the edges' share falls about as the scale grows.
        assert!(
            soft < soft_one * (1.0 + 1.0 / scale) / 2.0,
            "the text at {scale} is the text at 1 enlarged"
        );
    }

    set_dpi(96);
}
