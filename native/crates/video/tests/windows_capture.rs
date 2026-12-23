//! The screen read on Windows, each way (Windows.Graphics.Capture, DXGI
//! desktop duplication, GDI): run by the Windows job of
//! `.github/workflows/native.yml` and on a real desktop with
//! `cargo test -p schatter-video --test windows_capture -- --ignored --nocapture`.
//! What they print (the way, the size, the time a picture takes) is the
//! point on a real machine; what they assert holds on any desktop.
#![cfg(windows)]

use std::time::{Duration, Instant};

use schatter_video::Picture;
use schatter_video::capture::{Capturer, Target, Way, targets, window_alone};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{CreateSolidBrush, UpdateWindow};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// A window of one colour (`0x00bbggrr`), at `x, y` and of `w × h`, shown
/// and painted; on top of all others if `topmost`.
fn painted(name: &str, colour: u32, (x, y, w, h): (i32, i32, i32, i32), topmost: bool) -> HWND {
    unsafe extern "system" fn proc_(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        unsafe { DefWindowProcW(h, m, w, l) }
    }
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (class, title) = (wide(&format!("schatter-{name}")), wide(name));
    // SAFETY: a window of this test's own, made and shown on this thread.
    unsafe {
        let instance = GetModuleHandleW(std::ptr::null());
        let wc = WNDCLASSW {
            lpfnWndProc: Some(proc_),
            hInstance: instance,
            lpszClassName: class.as_ptr(),
            hbrBackground: CreateSolidBrush(colour),
            ..std::mem::zeroed()
        };
        assert!(RegisterClassW(&wc) != 0);
        let window = CreateWindowExW(
            if topmost { WS_EX_TOPMOST } else { 0 },
            class.as_ptr(),
            title.as_ptr(),
            WS_POPUP | WS_VISIBLE,
            x,
            y,
            w,
            h,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            instance,
            std::ptr::null(),
        );
        assert!(!window.is_null());
        UpdateWindow(window);
        window
    }
}

/// Lets the windows of this thread paint for a while.
fn pump(for_: Duration) {
    let until = Instant::now() + for_;
    while Instant::now() < until {
        // SAFETY: the usual message loop of this thread.
        unsafe {
            let mut msg: MSG = std::mem::zeroed();
            while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The share of a picture's pixels that are `(r, g, b)`.
fn share(picture: &Picture, (r, g, b): (u8, u8, u8)) -> f32 {
    let hits = picture
        .bgra
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| (p[2], p[1], p[0], p[3]) == (r, g, b, 255))
        .count();
    hits as f32 / (picture.width * picture.height).max(1) as f32
}

#[test]
#[ignore = "needs a Windows desktop"]
fn each_way_reads_the_desktop() {
    // SAFETY: plain queries of the system's metrics.
    let screen = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    let window = painted(
        "the desktop's test",
        0x0099_6633,
        (0, 0, screen.0, screen.1),
        true,
    );
    pump(Duration::from_millis(800));
    let mut worked = Vec::new();
    for way in [Way::Wgc, Way::Dxgi, Way::Gdi] {
        let mut capturer = Capturer::new().expect("a capturer");
        capturer.only(way);
        let started = Instant::now();
        let first = capturer.grab();
        let first_took = started.elapsed();
        let picture = match first {
            Ok(picture) => picture,
            Err(why) => {
                println!("{}: {why}", way.name());
                continue;
            }
        };
        // Ten more, timed: how fast this way is here.
        let started = Instant::now();
        for _ in 0..10 {
            capturer.grab().expect("a picture after the first");
        }
        let each = started.elapsed() / 10;
        let painted = share(&picture, (0x33, 0x66, 0x99));
        println!(
            "{}: {}x{}, {:.0} % painted, the first in {first_took:?}, then {each:?} each",
            way.name(),
            picture.width,
            picture.height,
            painted * 100.0
        );
        assert_eq!(
            picture.bgra.len(),
            picture.width as usize * picture.height as usize * 4
        );
        assert!(picture.bgra.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
        // The window covers the primary monitor, whatever else there is.
        let primary = (screen.0 as f32 * screen.1 as f32) / (picture.width * picture.height) as f32;
        assert!(
            painted > primary.min(1.0) * 0.9,
            "{}: the painted window is not in the picture",
            way.name()
        );
        assert_eq!(capturer.way(), Some(way));
        worked.push(way);
    }
    // GDI works wherever there is a desktop; what the program uses works.
    assert!(worked.contains(&Way::Gdi), "GDI did not read the screen");
    let mut chosen = Capturer::new().unwrap();
    chosen.grab().expect("the way the program uses");
    println!(
        "the program uses {}",
        chosen.way().map_or("nothing", Way::name)
    );
    // SAFETY: the window made above.
    unsafe { DestroyWindow(window) };
}

#[test]
#[ignore = "needs a Windows desktop"]
fn a_window_is_read_alone_where_windows_can() {
    // A window, and another over its left half.
    let shared = painted("shared alone", 0x0099_6633, (40, 40, 400, 300), false);
    let over = painted("lying over it", 0x0000_00ff, (40, 40, 200, 300), true);
    pump(Duration::from_millis(800));
    let id = targets()
        .into_iter()
        .find_map(|t| match t {
            Target::Window { id, title } if title == "shared alone" => Some(id),
            _ => None,
        })
        .expect("the window is offered");
    let mut capturer = Capturer::new().unwrap();
    capturer.aim(&format!("window:{id}"), false).unwrap();
    let picture = capturer.grab().expect("the window");
    let (blue, red) = (
        share(&picture, (0x33, 0x66, 0x99)),
        share(&picture, (0xff, 0, 0)),
    );
    println!(
        "{}: {}x{}, {:.0} % its own colour, {:.0} % of the one over it (alone: {})",
        capturer.way().map_or("nothing", Way::name),
        picture.width,
        picture.height,
        blue * 100.0,
        red * 100.0,
        window_alone()
    );
    if window_alone() && capturer.way() == Some(Way::Wgc) {
        assert!(blue > 0.9 && red < 0.05);
    } else {
        // Read from the screen: the half under the other window is that one.
        assert!(blue > 0.3 && red > 0.3);
    }
    // A window that is gone ends the share; it is never the screen.
    // SAFETY: the windows made above.
    unsafe {
        DestroyWindow(shared);
        DestroyWindow(over);
    }
    pump(Duration::from_millis(200));
    let started = Instant::now();
    let mut gone = None;
    while started.elapsed() < Duration::from_secs(15) {
        if let Err(why) = capturer.grab() {
            gone = Some(why);
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let why = gone.expect("a window that is gone ends the capture");
    println!("gone: {why}");
}
