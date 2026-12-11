//! On Windows: the program starts, draws its window (DirectX) and keeps
//! what it makes under %APPDATA% or where it is told. Its window is read
//! back with the program's own GDI capture and has to be more than one
//! colour. Run by the Windows CI job, and under Wine by `windows.sh`: Wine
//! has no DirectComposition, and Rune draws there on the processor.
#![cfg(windows)]

use std::io::BufRead;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use schatter_video::capture::{Capturer, Target, targets};

#[test]
#[ignore = "needs a Windows desktop and a graphics adapter (WARP will do)"]
fn the_window_is_drawn() {
    let dir = std::env::temp_dir().join(format!("schatter-window-{}", std::process::id()));
    let mut program = Command::new(env!("CARGO_BIN_EXE_schatter-native"))
        .arg("--trace")
        .env("SCHATTER_NATIVE_DIR", &dir)
        .env("SCHATTER_AUDIO", "null")
        .stdout(Stdio::piped())
        .spawn()
        .expect("the program");
    let out = program.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
            let _ = tx.send(line);
        }
    });
    let started = Instant::now();
    let identity = loop {
        if let Ok(line) = rx.recv_timeout(Duration::from_secs(1))
            && line.starts_with("TRACE identity")
        {
            break line;
        }
        assert!(
            started.elapsed() < Duration::from_secs(60),
            "the program never started"
        );
    };
    println!("{identity}");
    std::thread::sleep(Duration::from_secs(5));
    // Its window, by its title, captured alone.
    let window = targets().into_iter().find_map(|t| match t {
        Target::Window { id, title } if title.contains("Schatter") => Some(id),
        _ => None,
    });
    let id = window.expect("the program's window is there");
    let mut capturer = Capturer::new().unwrap();
    capturer.aim(&format!("window:{id}"), false).unwrap();
    let picture = capturer.grab().unwrap();
    let mut colours = std::collections::HashSet::new();
    for p in picture.bgra.as_chunks::<4>().0 {
        colours.insert((p[0], p[1], p[2]));
    }
    println!(
        "the window: {}x{}, {} colours",
        picture.width,
        picture.height,
        colours.len()
    );
    // Kept where it is asked for, to be seen beside the web client's:
    // its text is the system's font.
    if let Some(path) = std::env::var_os("WINDOW_SHOT") {
        let mut rgba = picture.bgra.clone();
        for p in rgba.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
            p[3] = 255;
        }
        image::RgbaImage::from_raw(picture.width, picture.height, rgba)
            .expect("the picture is its size")
            .save(&path)
            .expect("the picture is kept");
    }
    let _ = program.kill();
    let _ = program.wait();
    assert!(
        dir.join("identity.json").exists(),
        "the identity is kept where it was told"
    );
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        colours.len() > 50,
        "the window is {} colours",
        colours.len()
    );
}
