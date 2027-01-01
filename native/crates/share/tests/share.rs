//! A share from end to end, without a server and without the program: a
//! window painted in known colours is put on the display and shared, the
//! pictures are decoded, and the colours are looked for where they were
//! painted. Then what a share promises: a whole picture when asked, a
//! still screen about once a second, a target that is not there failing
//! (never the whole screen), stopping in a bounded time, and a caller that
//! takes nothing costing pictures and no memory.
//!
//! These need a display to paint on: X11 on Linux, a desktop on Windows.
//!
//! ```text
//! xvfb-run -a -s "-screen 0 1280x720x24" cargo test -p schatter-share --test share
//! ```
//!
//! Without one (or under Wayland, where the desktop would ask the person
//! what to share) each says "not run" and passes; with
//! `SCHATTER_SHARE_MUST_RUN` set, as in CI, that is a failure instead.

use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use schatter_share::{Codec, Coded, How, Options, Share, Taken};
use schatter_video::{Decoder, Picture, is_keyframe};

/// Red, green, blue.
type Rgb = (u8, u8, u8);
/// Left, top, width, height on the screen. On whole macroblocks, so that
/// the middle of each is the colour it was painted in.
type Rect = (u32, u32, u32, u32);

const GROUND: Rgb = (0x33, 0x66, 0x99);
const PATCH: Rgb = (0xe0, 0x10, 0x20);
const PATCH_AT: Rect = (96, 64, 256, 192);
/// A second patch, which comes and goes: what changes on the screen.
const BLINK: Rgb = (0x20, 0xc0, 0x40);
const BLINK_AT: Rect = (480, 320, 192, 128);

/// The window the tests paint: the ground over the whole screen, and the
/// patches on it.
#[cfg(target_os = "linux")]
mod desk {
    use super::{BLINK, BLINK_AT, GROUND, PATCH, PATCH_AT, Rect, Rgb};
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{ConnectionExt, CreateWindowAux, WindowClass};
    use x11rb::rust_connection::RustConnection;

    pub struct Desk {
        x: RustConnection,
        ground: u32,
        blink: u32,
        pub size: (u32, u32),
    }

    fn pixel((r, g, b): Rgb) -> u32 {
        u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b)
    }

    impl Desk {
        pub fn open() -> Option<Desk> {
            if std::env::var_os("DISPLAY").is_none_or(|d| d.is_empty())
                || schatter_video::wayland::is_wayland()
            {
                return None;
            }
            let (x, number) = x11rb::connect(None).ok()?;
            let screen = &x.setup().roots[number];
            let (root, depth) = (screen.root, screen.root_depth);
            let size = (
                u32::from(screen.width_in_pixels),
                u32::from(screen.height_in_pixels),
            );
            // The tests name colours as 8 bits each of red, green, blue.
            if depth != 24 && depth != 32 {
                eprintln!("a display of {depth} bits a pixel");
                return None;
            }
            let window = |parent: u32, (left, top, w, h): Rect, colour: Rgb| {
                let id = x.generate_id().unwrap();
                x.create_window(
                    0,
                    id,
                    parent,
                    left as i16,
                    top as i16,
                    w as u16,
                    h as u16,
                    0,
                    WindowClass::INPUT_OUTPUT,
                    0,
                    // Not a window manager's to place or to frame.
                    &CreateWindowAux::new()
                        .background_pixel(pixel(colour))
                        .override_redirect(1),
                )
                .unwrap();
                id
            };
            let ground = window(root, (0, 0, size.0, size.1), GROUND);
            let patch = window(ground, PATCH_AT, PATCH);
            let blink = window(ground, BLINK_AT, BLINK);
            x.map_window(patch).unwrap();
            x.map_window(ground).unwrap();
            let desk = Desk {
                x,
                ground,
                blink,
                size,
            };
            desk.settle(100);
            Some(desk)
        }

        /// Shows the patch that comes and goes, or takes it away.
        pub fn blink(&self, on: bool) {
            if on {
                self.x.map_window(self.blink).unwrap();
            } else {
                self.x.unmap_window(self.blink).unwrap();
            }
            self.x.flush().unwrap();
        }

        /// Waits until the server has done what was asked, and `ms` more.
        pub fn settle(&self, ms: u64) {
            self.x.get_input_focus().unwrap().reply().unwrap();
            std::thread::sleep(std::time::Duration::from_millis(ms));
        }

        /// The key of the painted window as a target, where the desktop
        /// offers windows of this kind (X11 does not: no window manager
        /// lists one it was told to leave alone).
        pub fn window_key(&self) -> Option<String> {
            None
        }
    }

    impl Drop for Desk {
        fn drop(&mut self) {
            let _ = self.x.destroy_window(self.ground);
            let _ = self.x.flush();
            let _ = self.x.get_input_focus().map(|c| c.reply());
        }
    }
}

#[cfg(windows)]
mod desk {
    use super::{BLINK, BLINK_AT, GROUND, PATCH, PATCH_AT, Rect, Rgb};
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{CreateSolidBrush, UpdateWindow};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    const TITLE: &str = "painted for the share's test";

    pub struct Desk {
        ground: HWND,
        blink: HWND,
        pub size: (u32, u32),
    }

    unsafe extern "system" fn proc_(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        unsafe { DefWindowProcW(h, m, w, l) }
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    /// As Windows has colours: 0x00bbggrr.
    fn colour((r, g, b): Rgb) -> u32 {
        u32::from(b) << 16 | u32::from(g) << 8 | u32::from(r)
    }

    /// A window class that paints itself in one colour, made once.
    fn class(name: &str, of: Rgb) -> Vec<u16> {
        let name = wide(name);
        // SAFETY: a class of this test's own; registering it a second
        // time fails and changes nothing.
        unsafe {
            let wc = WNDCLASSW {
                lpfnWndProc: Some(proc_),
                hInstance: GetModuleHandleW(std::ptr::null()),
                lpszClassName: name.as_ptr(),
                hbrBackground: CreateSolidBrush(colour(of)),
                ..std::mem::zeroed()
            };
            RegisterClassW(&wc);
        }
        name
    }

    impl Desk {
        pub fn open() -> Option<Desk> {
            // SAFETY: windows of this test's own, made and shown on this
            // thread, which also reads their messages (`settle`).
            unsafe {
                let instance = GetModuleHandleW(std::ptr::null());
                let (w, h) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
                if w < 720 || h < 480 {
                    return None;
                }
                let window = |class: &[u16], parent: HWND, style: u32, at: Rect| {
                    CreateWindowExW(
                        if parent.is_null() { WS_EX_TOPMOST } else { 0 },
                        class.as_ptr(),
                        wide(TITLE).as_ptr(),
                        style,
                        at.0 as i32,
                        at.1 as i32,
                        at.2 as i32,
                        at.3 as i32,
                        parent,
                        std::ptr::null_mut(),
                        instance,
                        std::ptr::null(),
                    )
                };
                let ground = window(
                    &class("schatter-share-ground", GROUND),
                    std::ptr::null_mut(),
                    WS_POPUP | WS_VISIBLE | WS_CLIPCHILDREN,
                    (0, 0, w as u32, h as u32),
                );
                if ground.is_null() {
                    return None;
                }
                let patch = window(
                    &class("schatter-share-patch", PATCH),
                    ground,
                    WS_CHILD | WS_VISIBLE,
                    PATCH_AT,
                );
                let blink = window(
                    &class("schatter-share-blink", BLINK),
                    ground,
                    WS_CHILD,
                    BLINK_AT,
                );
                assert!(!patch.is_null() && !blink.is_null());
                UpdateWindow(ground);
                let desk = Desk {
                    ground,
                    blink,
                    size: (w as u32, h as u32),
                };
                desk.settle(800);
                Some(desk)
            }
        }

        pub fn blink(&self, on: bool) {
            // SAFETY: a window of this test's own.
            unsafe {
                ShowWindow(self.blink, if on { SW_SHOWNA } else { SW_HIDE });
                UpdateWindow(self.ground);
            }
            self.settle(0);
        }

        /// Reads the windows' messages (their painting is asked for
        /// through them) for `ms`, and at least once.
        pub fn settle(&self, ms: u64) {
            let until = std::time::Instant::now() + std::time::Duration::from_millis(ms);
            loop {
                // SAFETY: the usual message loop of this thread.
                unsafe {
                    let mut msg: MSG = std::mem::zeroed();
                    while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
                if std::time::Instant::now() >= until {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }

        /// The key of the painted window as a target: it is offered by
        /// its title.
        pub fn window_key(&self) -> Option<String> {
            use schatter_share::{Target, targets};
            targets().into_iter().find_map(|t| match &t {
                Target::Window { title, .. } if title == TITLE => Some(t.key()),
                _ => None,
            })
        }
    }

    impl Drop for Desk {
        fn drop(&mut self) {
            // SAFETY: the window made above; its children go with it.
            unsafe { DestroyWindow(self.ground) };
            self.settle(0);
        }
    }
}

use desk::Desk;

/// The display is one: the tests that paint it run one at a time. On X11
/// a connection is held open meanwhile, because a server that `xvfb-run`
/// starts resets when its last client leaves, and one that resets turns
/// away whoever comes next.
fn one_at_a_time() -> MutexGuard<'static, ()> {
    static DISPLAY: Mutex<()> = Mutex::new(());
    #[cfg(target_os = "linux")]
    {
        static KEPT: std::sync::OnceLock<Option<x11rb::rust_connection::RustConnection>> =
            std::sync::OnceLock::new();
        KEPT.get_or_init(|| x11rb::connect(None).ok().map(|(c, _)| c));
    }
    DISPLAY.lock().unwrap_or_else(|e| e.into_inner())
}

/// The painted window on the display, or `None` where there is no display
/// to put it on.
fn desk() -> Option<(MutexGuard<'static, ()>, Desk)> {
    let alone = one_at_a_time();
    match Desk::open() {
        Some(desk) => Some((alone, desk)),
        None if std::env::var_os("SCHATTER_SHARE_MUST_RUN").is_some() => {
            panic!("no display to paint on, and SCHATTER_SHARE_MUST_RUN is set")
        }
        None => {
            eprintln!("no display to paint on: not run");
            None
        }
    }
}

/// The whole screen, without the pointer, which would be a change of its
/// own.
fn options() -> Options {
    Options {
        target: "screen".into(),
        pointer: false,
        preview: Some((432, 320)),
        ..Options::default()
    }
}

/// At 30 looks a second, as large as it is (up to 1920×1080), encoded on
/// the processor.
fn how() -> How {
    How {
        fps: 30,
        bitrate: 2_000_000,
        ..How::default()
    }
}

/// Waits for the next picture of a share, reading the window's messages
/// meanwhile (on Windows its painting depends on them).
fn next(desk: &Desk, taken: &Taken, within: Duration) -> Option<Coded> {
    let until = Instant::now() + within;
    loop {
        if let Ok(coded) = taken.pictures.try_recv() {
            return Some(coded);
        }
        if Instant::now() >= until {
            return None;
        }
        desk.settle(5);
    }
}

/// The colour in the middle of `rect`, which is given in pixels of a
/// screen of `screen`, in a picture of any size of that screen.
fn colour_at(picture: &Picture, screen: (u32, u32), rect: Rect) -> Rgb {
    let x = (rect.0 + rect.2 / 2) * picture.width / screen.0;
    let y = (rect.1 + rect.3 / 2) * picture.height / screen.1;
    let at = ((y * picture.width + x) * 4) as usize;
    let p = &picture.bgra[at..at + 4];
    (p[2], p[1], p[0])
}

/// Whether a colour that went through the codec is the one painted.
fn is(got: Rgb, want: Rgb) -> bool {
    let near = |a: u8, b: u8| a.abs_diff(b) <= 12;
    near(got.0, want.0) && near(got.1, want.1) && near(got.2, want.2)
}

/// A place on the ground that no patch covers.
const GROUND_AT: Rect = (800, 96, 64, 64);

#[test]
fn a_painted_window_is_shared_and_its_colours_arrive() {
    let Some((_alone, desk)) = desk() else { return };
    let (share, taken) = Share::queued(options(), how(), 64).unwrap();
    let mut decoder = Decoder::new().unwrap();

    // The first picture is a whole one, and shows what was painted.
    let first = next(&desk, &taken, Duration::from_secs(10)).expect("a first picture");
    assert!(first.whole, "the first picture is a whole one");
    assert!(is_keyframe(&first.frame));
    let picture = decoder.decode(&first.frame).unwrap().expect("a picture");
    println!(
        "the screen is {}x{}, shared as {}x{}; the first picture has {} bytes",
        desk.size.0,
        desk.size.1,
        picture.width,
        picture.height,
        first.frame.len()
    );
    assert!(picture.width <= 1920 && picture.height <= 1080);
    assert!(picture.width.is_multiple_of(2) && picture.height.is_multiple_of(2));
    let seen = |picture: &Picture, rect| colour_at(picture, desk.size, rect);
    assert!(is(seen(&picture, GROUND_AT), GROUND), "the ground");
    assert!(is(seen(&picture, PATCH_AT), PATCH), "the patch");
    assert!(
        is(seen(&picture, BLINK_AT), GROUND),
        "nothing yet where the second patch comes"
    );

    // What changes on the screen arrives: the second patch.
    desk.blink(true);
    let until = Instant::now() + Duration::from_secs(10);
    let mut newest = picture;
    while !is(seen(&newest, BLINK_AT), BLINK) {
        let left = until.saturating_duration_since(Instant::now());
        let coded = next(&desk, &taken, left).expect("the second patch never arrived");
        if let Some(picture) = decoder.decode(&coded.frame).unwrap() {
            newest = picture;
        }
    }
    assert!(is(seen(&newest, PATCH_AT), PATCH), "the first patch stays");
    assert!(is(seen(&newest, GROUND_AT), GROUND), "and the ground");

    // The small picture for whoever shares: the same screen, smaller.
    let small = taken
        .previews
        .recv_timeout(Duration::from_secs(5))
        .expect("a preview");
    assert!(small.width <= 432 && small.height <= 320, "{small:?}");
    assert!(is(seen(&small, PATCH_AT), PATCH), "the preview's patch");
    assert!(is(seen(&small, GROUND_AT), GROUND), "the preview's ground");

    assert!(taken.failed.try_recv().is_err(), "it did not fail");
    assert!(!share.has_sound(), "no sound was asked for");
    drop(share);

    // The window alone, where the desktop offers it as a target: as large
    // as the screen, and the same colours.
    if let Some(key) = desk.window_key() {
        let (_share, taken) = Share::queued(
            Options {
                target: key.clone(),
                ..options()
            },
            how(),
            64,
        )
        .unwrap();
        let first = next(&desk, &taken, Duration::from_secs(10))
            .unwrap_or_else(|| panic!("{key}: {:?}", taken.failed.try_recv()));
        let picture = Decoder::new()
            .unwrap()
            .decode(&first.frame)
            .unwrap()
            .expect("a picture");
        println!(
            "{key} alone is shared as {}x{}",
            picture.width, picture.height
        );
        assert!(is(seen(&picture, PATCH_AT), PATCH), "the window's patch");
        assert!(is(seen(&picture, GROUND_AT), GROUND), "the window's ground");
    }
}

#[test]
fn a_whole_picture_asked_for_comes() {
    let Some((_alone, desk)) = desk() else { return };
    let (share, taken) = Share::queued(options(), how(), 64).unwrap();
    let first = next(&desk, &taken, Duration::from_secs(10)).expect("a first picture");
    assert!(first.whole);
    // Nothing changes, so nothing is due for the rest of a second: what
    // comes now comes because it was asked for.
    desk.settle(200);
    while taken.pictures.try_recv().is_ok() {}
    let asked = Instant::now();
    share.whole_picture();
    let coded = next(&desk, &taken, Duration::from_millis(700)).expect("the picture asked for");
    println!(
        "a whole picture {:?} after it was asked for",
        asked.elapsed()
    );
    assert!(coded.whole, "it is a whole one");
    assert!(is_keyframe(&coded.frame));
    // And it is one: a decoder that has seen nothing else shows it.
    let picture = Decoder::new()
        .unwrap()
        .decode(&coded.frame)
        .unwrap()
        .expect("a picture");
    assert!(is(colour_at(&picture, desk.size, PATCH_AT), PATCH));
    // Asked once, given once.
    let after = next(&desk, &taken, Duration::from_millis(1500)).expect("the still screen");
    assert!(!after.whole, "the picture after it is not a whole one");
}

/// Where two pictures plainly differ, in words.
fn difference(a: &Picture, b: &Picture) -> String {
    if (a.width, a.height) != (b.width, b.height) {
        return "another size".into();
    }
    let (mut n, mut from, mut to) = (0, (u32::MAX, u32::MAX), (0, 0));
    let pixels = a
        .bgra
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.bgra.as_chunks::<4>().0);
    for (i, (p, q)) in pixels.enumerate() {
        if p.iter().zip(q).any(|(p, q)| p.abs_diff(*q) > 32) {
            let at = (i as u32 % a.width, i as u32 / a.width);
            n += 1;
            from = (from.0.min(at.0), from.1.min(at.1));
            to = (to.0.max(at.0), to.1.max(at.1));
        }
    }
    match n {
        0 => "nothing to be seen".into(),
        _ => format!("{n} pixels between {from:?} and {to:?}"),
    }
}

#[test]
fn a_still_screen_is_a_picture_a_second() {
    let Some((_alone, desk)) = desk() else { return };
    let (_share, taken) = Share::queued(options(), how(), 64).unwrap();
    let first = next(&desk, &taken, Duration::from_secs(10)).expect("a first picture");
    let mut decoder = Decoder::new().unwrap();
    let mut shown = decoder.decode(&first.frame).unwrap().expect("a picture");
    // What the start itself may still have drawn is let pass.
    desk.settle(1500);
    while let Ok(coded) = taken.pictures.try_recv() {
        shown = decoder.decode(&coded.frame).unwrap().unwrap_or(shown);
    }
    let began = Instant::now();
    let mut at = Vec::new();
    while began.elapsed() < Duration::from_millis(4500) {
        if let Some(coded) = next(&desk, &taken, Duration::from_millis(100)) {
            assert!(!coded.whole, "nobody asked for a whole picture");
            at.push(began.elapsed());
            // Where one differs, should there be too many of them.
            if let Some(now) = decoder.decode(&coded.frame).unwrap() {
                println!("at {:?}: {}", began.elapsed(), difference(&shown, &now));
                shown = now;
            }
        }
    }
    println!("a still screen at 30 looks a second: pictures at {at:?}");
    // It says so itself: the looks that found nothing new are counted, as
    // pictures whoever watches has.
    let did = taken.seconds.try_iter().last();
    println!("{did:?}");
    // One a second, give or take the one at either end; at 30 looks a
    // second a screen sent as it is looked at would be 135.
    assert!((3..=5).contains(&at.len()), "{} pictures", at.len());
    for pair in at.windows(2) {
        let apart = pair[1] - pair[0];
        assert!(apart >= Duration::from_millis(900), "{apart:?} apart");
    }
}

#[test]
fn a_target_that_is_not_there_fails_and_is_never_the_screen() {
    let Some((_alone, desk)) = desk() else { return };
    // A window that was closed, a monitor that was unplugged.
    for key in ["window:4194303", "monitor:9"] {
        assert!(schatter_share::targets().iter().all(|t| t.key() != key));
        let (share, taken) = Share::queued(
            Options {
                target: key.into(),
                ..options()
            },
            how(),
            64,
        )
        .unwrap();
        // Waited for with the window's messages read: on Windows, listing
        // what can be shared asks every window for its title, this
        // thread's too.
        let until = Instant::now() + Duration::from_secs(5);
        let why = loop {
            if let Ok(why) = taken.failed.try_recv() {
                break why;
            }
            assert!(
                Instant::now() < until,
                "{key} is not there and the share did not fail"
            );
            desk.settle(5);
        };
        println!("{key}: {why}");
        // The failure ended it, and not one picture was made.
        let until = Instant::now() + Duration::from_secs(2);
        while !share.ended() {
            assert!(Instant::now() < until, "{key}: the thread goes on");
            desk.settle(10);
        }
        assert_eq!(taken.pictures.try_iter().count(), 0, "{key} gave pictures");
        assert_eq!(taken.previews.try_iter().count(), 0, "{key} gave a preview");
    }
    // The whole screen, asked for, is still shared.
    let (_share, taken) = Share::queued(options(), how(), 64).unwrap();
    assert!(next(&desk, &taken, Duration::from_secs(10)).is_some());
}

#[test]
fn stopping_ends_the_thread_in_a_bounded_time() {
    let Some((_alone, desk)) = desk() else { return };
    // At one look a second the thread sleeps longest between looks.
    for fps in [30, 1] {
        let (mut share, taken) = Share::queued(options(), How { fps, ..how() }, 64).unwrap();
        next(&desk, &taken, Duration::from_secs(10)).expect("a first picture");
        assert!(!share.ended());
        let asked = Instant::now();
        share.stop();
        while !share.ended() {
            assert!(
                asked.elapsed() < Duration::from_secs(3),
                "at {fps} a second the thread still runs"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        println!("at {fps} a second it ended {:?} after", asked.elapsed());
        // Nothing comes after the end: the queue is closed, not only empty.
        while taken.pictures.try_recv().is_ok() {}
        assert!(matches!(
            taken.pictures.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Disconnected)
        ));
        assert!(taken.failed.try_recv().is_err(), "stopping is no failure");
    }
}

#[test]
fn a_caller_that_takes_nothing_loses_pictures_and_holds_up_nothing() {
    let Some((_alone, desk)) = desk() else { return };
    const QUEUED: usize = 4;
    let (mut share, taken) = Share::queued(options(), how(), QUEUED).unwrap();
    // The screen changes all the time, and nothing is taken.
    let began = Instant::now();
    let mut on = false;
    while began.elapsed() < Duration::from_secs(4) {
        on = !on;
        desk.blink(on);
        desk.settle(60);
    }
    let lost = taken.lost_pictures();
    println!("nothing taken for 4 s: {lost} pictures dropped");
    // The share went on at its pace and dropped what found no room;
    assert!(lost >= 10, "only {lost} pictures were dropped");
    assert!(!share.ended(), "it runs");
    assert!(taken.failed.try_recv().is_err(), "it did not fail");
    // what waits is what the queue holds, and no more.
    let waiting = taken.pictures.try_iter().count();
    assert!(waiting <= QUEUED, "{waiting} pictures wait");
    assert!(taken.previews.try_iter().count() <= 1);
    // It still answers: a whole picture when asked, and its end.
    share.whole_picture();
    let until = Instant::now() + Duration::from_secs(2);
    loop {
        let left = until.saturating_duration_since(Instant::now());
        let coded = next(&desk, &taken, left).expect("a whole picture after all that");
        if coded.whole {
            break;
        }
    }
    let asked = Instant::now();
    share.stop();
    while !share.ended() {
        assert!(asked.elapsed() < Duration::from_secs(3), "it does not end");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Told otherwise while it runs: rates go on in the same stream, another
/// size and another codec begin one with a whole picture, and a pause
/// hands on nothing.
#[test]
fn a_share_that_runs_is_told_and_goes_on() {
    let Some((_alone, desk)) = desk() else { return };
    let (share, taken) = Share::queued(options(), how(), 64).unwrap();
    let first = next(&desk, &taken, Duration::from_secs(10)).expect("a first picture");
    assert_eq!((first.codec, first.whole), (Codec::H264, true));
    desk.settle(300);
    while taken.pictures.try_recv().is_ok() {}
    // Another bit rate and pace: no whole picture for that.
    share.set(How {
        fps: 20,
        bitrate: 600_000,
        ..how()
    });
    let same = next(&desk, &taken, Duration::from_secs(3)).expect("the share goes on");
    assert!(!same.whole, "a new bit rate is no new stream");
    // Two thirds of its size, on a screen that does not change: at once.
    share.set(How {
        scale: (2, 3),
        ..how()
    });
    let asked = Instant::now();
    let smaller = loop {
        let coded = next(&desk, &taken, Duration::from_millis(700)).expect("the smaller picture");
        if coded.whole {
            break coded;
        }
    };
    println!("smaller {:?} after it was asked for", asked.elapsed());
    let picture = Decoder::new()
        .unwrap()
        .decode(&smaller.frame)
        .unwrap()
        .expect("a picture");
    let (w, h) = (desk.size.0.min(1920) * 2 / 3, desk.size.1.min(1080) * 2 / 3);
    assert!(
        picture.width <= w && picture.height <= h && picture.width + 4 >= w.min(h * 4 / 3),
        "{picture:?} of {:?}",
        desk.size
    );
    assert!(is(colour_at(&picture, desk.size, PATCH_AT), PATCH));
    // In VP8: the same screen, whole.
    share.set(How {
        codec: Codec::Vp8,
        ..how()
    });
    let vp8 = loop {
        let coded = next(&desk, &taken, Duration::from_secs(3)).expect("a picture in VP8");
        if coded.codec == Codec::Vp8 {
            break coded;
        }
    };
    assert!(vp8.whole);
    let picture = schatter_video::Vp8Decoder::new()
        .decode(&vp8.frame)
        .unwrap()
        .expect("a picture");
    assert!(is(colour_at(&picture, desk.size, PATCH_AT), PATCH));
    // Paused, nothing comes, not even once a second; then it goes on.
    share.pause(true);
    desk.settle(400);
    while taken.pictures.try_recv().is_ok() {}
    assert!(next(&desk, &taken, Duration::from_millis(1500)).is_none());
    share.pause(false);
    share.whole_picture();
    let after = next(&desk, &taken, Duration::from_secs(3)).expect("it goes on");
    assert!(after.whole);
    assert!(taken.failed.try_recv().is_err(), "it did not fail");
}

/// Asked for the graphics card: with one that does what it should or
/// without any, there is a picture, and it is the screen.
#[test]
fn asking_for_the_card_gives_a_picture_either_way() {
    let Some((_alone, desk)) = desk() else { return };
    let card = How {
        card: true,
        ..how()
    };
    let (share, taken) = Share::queued(options(), card, 64).unwrap();
    // A card is tried first, which takes it a moment.
    let first = next(&desk, &taken, Duration::from_secs(30)).expect("a first picture");
    let picture = Decoder::new()
        .unwrap()
        .decode(&first.frame)
        .unwrap()
        .expect("a picture");
    assert!(is(colour_at(&picture, desk.size, PATCH_AT), PATCH));
    let did = loop {
        desk.settle(20);
        if let Ok(did) = taken.seconds.try_recv() {
            break did;
        }
        assert!(!share.ended());
    };
    println!(
        "asked for the card: encoded on the {}",
        if did.hardware { "card" } else { "processor" }
    );
}

/// Takes pictures only while there is room for them.
struct Room {
    room: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pictures: std::sync::mpsc::Sender<bool>,
    seconds: std::sync::mpsc::Sender<u32>,
}

impl schatter_share::Taker for Room {
    fn picture(&mut self, _codec: Codec, _frame: Vec<u8>, whole: bool) {
        let _ = self.pictures.send(whole);
    }

    fn room(&mut self) -> bool {
        self.room.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn second(&mut self, did: schatter_share::Second) {
        let _ = self.seconds.send(did.skipped);
    }

    fn failed(&mut self, why: String) {
        panic!("{why}");
    }
}

/// Without room for a picture none is made to wait, though the screen
/// changes; those left out are counted, a whole one asked for meanwhile
/// is not forgotten, and with room again the share goes on.
#[test]
fn no_picture_is_made_that_would_have_to_wait() {
    use std::sync::atomic::Ordering;
    let Some((_alone, desk)) = desk() else { return };
    let room = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let (picture_tx, pictures) = std::sync::mpsc::channel();
    let (second_tx, seconds) = std::sync::mpsc::channel();
    let taker = Room {
        room: room.clone(),
        pictures: picture_tx,
        seconds: second_tx,
    };
    // Reading the windows' messages meanwhile, as `next` does: on Windows
    // a window whose thread only waits is not painted.
    let next = |within: Duration| {
        let until = Instant::now() + within;
        loop {
            match pictures.try_recv() {
                Err(std::sync::mpsc::TryRecvError::Empty) if Instant::now() < until => {
                    desk.settle(5);
                }
                got => return got,
            }
        }
    };
    let share = Share::start(options(), how(), taker, |_| {}).unwrap();
    assert_eq!(next(Duration::from_secs(10)), Ok(true));
    room.store(false, Ordering::Relaxed);
    // The one that was being made meanwhile.
    desk.settle(300);
    while pictures.try_recv().is_ok() {}
    while seconds.try_recv().is_ok() {}
    share.whole_picture();
    for n in 0..25 {
        desk.blink(n % 2 == 0);
        desk.settle(100);
    }
    assert_eq!(pictures.try_iter().count(), 0, "made with no room for it");
    assert!(seconds.try_iter().sum::<u32>() > 0, "not said");
    room.store(true, Ordering::Relaxed);
    assert_eq!(
        next(Duration::from_secs(5)),
        Ok(true),
        "the whole one that was asked for"
    );
}
