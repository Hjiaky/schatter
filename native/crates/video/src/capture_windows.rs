//! Reading this machine's screen on Windows: all of it, one monitor, or one
//! window, with the pointer drawn in if one wants. The same interface as
//! the X11 capture (`capture.rs`).
//!
//! Three ways, the best first:
//!
//! - **Windows.Graphics.Capture** (`win_wgc.rs`, Windows 10 1903 and
//!   later): what the compositor holds, from the GPU, for a monitor or a
//!   window alone (what lies over it is not shared), the pointer and the
//!   yellow border as options.
//! - **DXGI desktop duplication** (`win_dxgi.rs`, Windows 8 and later):
//!   a monitor from the GPU, the pointer drawn here from the shape DXGI
//!   hands over. Not for windows.
//! - **GDI**, as before: the screen copied by the CPU, slow, and black
//!   where a window is drawn by the GPU only.
//!
//! The first that can be built is used. One that is lost while it runs (a
//! display changed, the machine slept, the GPU was reset, a prompt or the
//! lock screen took the desktop) is built again, or given up for the next
//! when that fails or keeps happening (`pixels::Ladder`); the best is tried
//! again later. While none works, the last picture is sent for at most
//! [`HOLD`], then the share ends with the reason. A window or monitor that
//! is gone ends it at once: the whole screen is never shown in its place.
//! Everything runs on the thread that calls [`Capturer::grab`], the share's;
//! nothing waits without an end.
//!
//! `SCHATTER_CAPTURE=wgc|dxgi|gdi` takes one way only, for trying them.
//!
//! Never run by its author on Windows itself: written against the Windows
//! API and checked by the compiler, and under Wine, where only GDI exists
//! (see `native/RELEASE.md`).

use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::null_mut;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, RECT, TRUE};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleBitmap,
    CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject, EnumDisplayMonitors, GetDC,
    GetDIBits, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, ReleaseDC, SRCCOPY, SelectObject,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CURSOR_SHOWING, CURSORINFO, DI_NORMAL, DrawIconEx, EnumWindows, GetCursorInfo, GetIconInfo,
    GetSystemMetrics, GetWindowRect, GetWindowTextW, ICONINFO, IsWindow, IsWindowVisible,
    SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
};

use crate::pixels::{Ladder, Rect};
use crate::{MAX_DIMENSION, Picture};

#[path = "win_dxgi.rs"]
mod dxgi;
#[path = "win_wgc.rs"]
mod wgc;

/// While no way of capturing works, the last picture is sent for this
/// long; then the share ends.
pub const HOLD: Duration = Duration::from_secs(10);
/// While none works, building one is tried at most this often.
const RETRY: Duration = Duration::from_millis(500);

/// What can be shared: the whole screen, a monitor, a window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Screen,
    Monitor {
        n: u32,
        x: i16,
        y: i16,
        width: u16,
        height: u16,
    },
    /// A window, by its handle (kept whole: a handle is sign-extended,
    /// and cutting it to 32 bits could name another window) and title.
    Window {
        id: isize,
        title: String,
    },
    /// Not on Windows; here so that the program names the same choices.
    Portal,
}

impl Target {
    pub fn key(&self) -> String {
        match self {
            Target::Screen => "screen".into(),
            Target::Monitor { n, .. } => format!("monitor:{n}"),
            Target::Window { id, .. } => format!("window:{id}"),
            Target::Portal => "portal".into(),
        }
    }
}

/// The target of `key` among `there`, as on X11 (`capture.rs`).
pub fn choose(there: Vec<Target>, key: &str) -> Result<Target, String> {
    if key.is_empty() || key == "screen" {
        return Ok(Target::Screen);
    }
    there
        .into_iter()
        .find(|t| t.key() == key)
        .ok_or_else(|| "what was chosen to share is not there".into())
}

/// What there is to share right now.
pub fn targets() -> Vec<Target> {
    let mut out = vec![Target::Screen];
    let monitors = monitors();
    if monitors.len() > 1 {
        for (i, (_, r)) in monitors.into_iter().take(16).enumerate() {
            out.push(Target::Monitor {
                n: i as u32 + 1,
                x: r.x.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
                y: r.y.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
                width: r.width.clamp(0, u16::MAX as i32) as u16,
                height: r.height.clamp(0, u16::MAX as i32) as u16,
            });
        }
    }
    out.extend(
        top_windows()
            .into_iter()
            .take(64)
            .map(|(id, title)| Target::Window { id, title }),
    );
    out
}

/// Whether a window is read alone (Windows.Graphics.Capture), so that what
/// lies over it is not shared; else it is read from the screen where it
/// stands. Where Windows.Graphics.Capture is lost in a share, the window is
/// read from the screen after all.
pub fn window_alone() -> bool {
    wgc::supported()
}

/// The monitors, at most 16: their handles and where they are.
fn monitors() -> Vec<(HMONITOR, Rect)> {
    unsafe extern "system" fn each(monitor: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
        // SAFETY: `data` is the vector passed below, alive for the call.
        let found = unsafe { &mut *(data as *mut Vec<(HMONITOR, Rect)>) };
        let mut info: MONITORINFO = unsafe { zeroed() };
        info.cbSize = size_of::<MONITORINFO>() as u32;
        if unsafe { GetMonitorInfoW(monitor, &mut info) } != 0 && found.len() < 16 {
            let r = info.rcMonitor;
            found.push((
                monitor,
                Rect {
                    x: r.left,
                    y: r.top,
                    width: r.right.saturating_sub(r.left),
                    height: r.bottom.saturating_sub(r.top),
                },
            ));
        }
        TRUE
    }
    let mut found: Vec<(HMONITOR, Rect)> = Vec::new();
    // SAFETY: the callback only writes into `found`, which outlives the call.
    unsafe {
        EnumDisplayMonitors(
            null_mut(),
            std::ptr::null(),
            Some(each),
            &mut found as *mut _ as LPARAM,
        );
    }
    found
}

fn top_windows() -> Vec<(isize, String)> {
    unsafe extern "system" fn each(hwnd: HWND, data: LPARAM) -> BOOL {
        // SAFETY: `data` is the vector passed below, alive for the call.
        let found = unsafe { &mut *(data as *mut Vec<(isize, String)>) };
        if unsafe { IsWindowVisible(hwnd) } == 0 || found.len() >= 64 {
            return TRUE;
        }
        let mut text = [0u16; 128];
        let n = unsafe { GetWindowTextW(hwnd, text.as_mut_ptr(), text.len() as i32) };
        if n > 0 {
            let title: String = String::from_utf16_lossy(&text[..(n as usize).min(text.len())])
                .chars()
                .filter(|c| !c.is_control())
                .take(80)
                .collect();
            if !title.trim().is_empty() {
                found.push((hwnd as isize, title));
            }
        }
        TRUE
    }
    let mut found: Vec<(isize, String)> = Vec::new();
    // SAFETY: the callback only writes into `found`, which outlives the call.
    unsafe {
        EnumWindows(Some(each), &mut found as *mut _ as LPARAM);
    }
    found
}

/// A way of capturing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// Windows.Graphics.Capture.
    Wgc,
    /// DXGI desktop duplication.
    Dxgi,
    /// GDI.
    Gdi,
}

impl Way {
    pub fn name(self) -> &'static str {
        match self {
            Way::Wgc => "Windows.Graphics.Capture",
            Way::Dxgi => "DXGI desktop duplication",
            Way::Gdi => "GDI",
        }
    }

    /// The way `SCHATTER_CAPTURE` names, if it names one.
    fn from_env() -> Option<Way> {
        match std::env::var("SCHATTER_CAPTURE").ok()?.as_str() {
            "wgc" => Some(Way::Wgc),
            "dxgi" => Some(Way::Dxgi),
            "gdi" => Some(Way::Gdi),
            _ => None,
        }
    }
}

/// Why a way gave no picture.
#[derive(Debug)]
enum Fault {
    /// It may work again when built again, or another way may.
    Lost(String),
    /// What was shared is not there any more: the share ends.
    Gone(String),
}

impl Fault {
    fn lost(why: impl std::fmt::Display) -> Self {
        Fault::Lost(why.to_string())
    }
}

/// One way at work.
enum Source {
    Wgc(wgc::Capture),
    Dxgi(dxgi::Capture),
    Gdi(Gdi),
}

impl Source {
    fn way(&self) -> Way {
        match self {
            Source::Wgc(_) => Way::Wgc,
            Source::Dxgi(_) => Way::Dxgi,
            Source::Gdi(_) => Way::Gdi,
        }
    }

    /// Looks again: whether there is something new since the last look.
    fn look(&mut self) -> Result<bool, Fault> {
        match self {
            Source::Wgc(c) => c.look(),
            Source::Dxgi(c) => c.look(),
            Source::Gdi(c) => c.look(),
        }
    }

    /// What it saw at the last look, if it saw anything yet.
    fn picture(&self) -> Option<&Picture> {
        match self {
            Source::Wgc(c) => Some(c.picture()),
            Source::Dxgi(c) => Some(c.picture()),
            Source::Gdi(c) => c.last.as_ref(),
        }
    }

    /// The last picture it gave, if it gave one.
    fn last(self) -> Option<Picture> {
        match self {
            Source::Wgc(c) => c.last(),
            Source::Dxgi(c) => c.last(),
            Source::Gdi(c) => c.last,
        }
    }
}

/// What a look found: a way's picture, new or as it was, or that no way
/// works for the moment and the last picture is held.
enum Seen {
    New,
    Same,
    Held,
}

/// What a target is, made concrete for building a way.
enum Aim {
    /// Monitors, by handle and place (the whole screen is all of them).
    Monitors(Vec<(HMONITOR, Rect)>),
    Window(HWND),
}

pub struct Capturer {
    target: Target,
    pointer: bool,
    border: bool,
    ways: Vec<Way>,
    ladder: Ladder,
    source: Option<Source>,
    /// The last picture, sent again while no way works (for [`HOLD`]).
    held: Option<Picture>,
    failing_since: Option<Instant>,
    /// While no way works: when building one is tried next.
    retry_at: Option<Instant>,
    size: (u32, u32),
}

impl Capturer {
    pub fn new() -> Result<Self, String> {
        let mut capturer = Self {
            target: Target::Screen,
            pointer: false,
            border: false,
            ways: Vec::new(),
            ladder: Ladder::new(1),
            source: None,
            held: None,
            failing_since: None,
            retry_at: None,
            size: (0, 0),
        };
        capturer.plan(None);
        let (_, whole) = capturer.aim_at()?;
        capturer.size = (whole.width as u32, whole.height as u32);
        Ok(capturer)
    }

    /// As on X11 (`capture.rs`): what is not there fails, and is never the
    /// whole screen in its place.
    pub fn aim(&mut self, target: &str, pointer: bool) -> Result<(), String> {
        self.target = choose(targets(), target)?;
        self.pointer = pointer;
        self.plan(None);
        Ok(())
    }

    /// Whether Windows draws its yellow border around what is shared
    /// (Windows.Graphics.Capture only; Windows 11 and later can leave it
    /// out). Off unless asked for: the voice panel shows what is shared.
    pub fn border(&mut self, border: bool) {
        self.border = border;
        self.plan(None);
    }

    /// Takes `way` only, whatever `SCHATTER_CAPTURE` says: for tests.
    pub fn only(&mut self, way: Way) {
        self.plan(Some(way));
    }

    /// The way that gave the last picture, if one did.
    pub fn way(&self) -> Option<Way> {
        self.source.as_ref().map(Source::way)
    }

    /// The size of the last picture (or of the screen, before the first).
    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// The ways for the target, from the start.
    fn plan(&mut self, only: Option<Way>) {
        self.ways = match only.or_else(Way::from_env) {
            Some(way) => vec![way],
            None => match self.target {
                Target::Window { .. } => vec![Way::Wgc, Way::Gdi],
                _ => vec![Way::Wgc, Way::Dxgi, Way::Gdi],
            },
        };
        self.ladder = Ladder::new(self.ways.len());
        self.source = None;
        self.held = None;
        self.failing_since = None;
        self.retry_at = None;
    }

    /// The target, as it is now: `Err` when it is gone.
    fn aim_at(&self) -> Result<(Aim, Rect), String> {
        let all = monitors();
        match &self.target {
            Target::Screen | Target::Portal => {
                // SAFETY: plain queries of the system's metrics.
                let whole = unsafe {
                    Rect {
                        x: GetSystemMetrics(SM_XVIRTUALSCREEN),
                        y: GetSystemMetrics(SM_YVIRTUALSCREEN),
                        width: GetSystemMetrics(SM_CXVIRTUALSCREEN),
                        height: GetSystemMetrics(SM_CYVIRTUALSCREEN),
                    }
                };
                if all.is_empty() {
                    return Ok((Aim::Monitors(Vec::new()), whole));
                }
                let rects: Vec<Rect> = all.iter().map(|(_, r)| *r).collect();
                let (whole, _) = crate::pixels::layout(&rects)?;
                Ok((Aim::Monitors(all), whole))
            }
            Target::Monitor { x, y, .. } => {
                let found = all
                    .into_iter()
                    .find(|(_, r)| r.x == i32::from(*x) && r.y == i32::from(*y))
                    .ok_or("the monitor that was shared is gone")?;
                Ok((Aim::Monitors(vec![found]), found.1))
            }
            Target::Window { id, .. } => {
                let hwnd = *id as HWND;
                // SAFETY: asks whether the handle names a window, nothing more.
                if unsafe { IsWindow(hwnd) } == 0 {
                    return Err("the window that was shared is gone".into());
                }
                let mut rect: RECT = unsafe { zeroed() };
                // SAFETY: a window that is gone makes this fail, nothing more.
                unsafe { GetWindowRect(hwnd, &mut rect) };
                Ok((
                    Aim::Window(hwnd),
                    Rect {
                        x: rect.left,
                        y: rect.top,
                        width: rect.right.saturating_sub(rect.left),
                        height: rect.bottom.saturating_sub(rect.top),
                    },
                ))
            }
        }
    }

    fn build(&self, way: Way) -> Result<Source, Fault> {
        let (aim, _) = self.aim_at().map_err(Fault::Gone)?;
        match (way, aim) {
            (Way::Wgc, Aim::Monitors(list)) => {
                wgc::Capture::monitors(&list, self.pointer, self.border).map(Source::Wgc)
            }
            (Way::Wgc, Aim::Window(hwnd)) => {
                wgc::Capture::window(hwnd, self.pointer, self.border).map(Source::Wgc)
            }
            (Way::Dxgi, Aim::Monitors(list)) => {
                dxgi::Capture::monitors(&list, self.pointer).map(Source::Dxgi)
            }
            (Way::Dxgi, Aim::Window(_)) => Err(Fault::lost("DXGI does not read windows")),
            (Way::Gdi, _) => Ok(Source::Gdi(Gdi {
                target: self.target.clone(),
                pointer: self.pointer,
                last: None,
            })),
        }
    }

    /// While no way works: the last picture, for [`HOLD`]; then `why`.
    fn hold(&mut self, why: String, now: Instant) -> Result<Seen, String> {
        let since = *self.failing_since.get_or_insert(now);
        if self.held.is_some() && now.saturating_duration_since(since) < HOLD {
            Ok(Seen::Held)
        } else {
            Err(why)
        }
    }

    /// What is shared now, and whether it may be another picture than at
    /// the last look (`false`: it is the same). Alpha is 255.
    pub fn look(&mut self) -> Result<(&Picture, bool), String> {
        let seen = self.see()?;
        let (picture, changed) = match seen {
            Seen::Held => (self.held.as_ref(), false),
            seen => (
                self.source.as_ref().and_then(Source::picture),
                matches!(seen, Seen::New),
            ),
        };
        let picture = picture.ok_or("the screen cannot be read")?;
        self.size = (picture.width, picture.height);
        Ok((picture, changed))
    }

    /// What is shared now, as a picture of its own ([`Capturer::look`]).
    pub fn grab(&mut self) -> Result<Picture, String> {
        self.look().map(|(picture, _)| picture.clone())
    }

    fn see(&mut self) -> Result<Seen, String> {
        // A window that is gone ends the share at once, whatever the way.
        if let Target::Window { id, .. } = self.target
            // SAFETY: asks whether the handle names a window, nothing more.
            && unsafe { IsWindow(id as HWND) } == 0
        {
            self.source = None;
            return Err("the window that was shared is gone".into());
        }
        // Each turn builds a way or takes a picture; a way is given up or
        // built again at most a few times before this ends.
        let mut fresh = false;
        for _ in 0..self.ways.len() * 4 + 2 {
            let now = Instant::now();
            // From below, the best way now and then.
            if self.source.is_some()
                && self.ladder.climb_due(now)
                && let Some(&best_way) = self.ways.first()
                && let Ok(best) = self.build(best_way)
            {
                log::info!("the screen is captured with {} again", best_way.name());
                self.source = Some(best);
                fresh = true;
                self.ladder.climbed();
            }
            if self.source.is_none() {
                if self.retry_at.is_some_and(|at| now < at) {
                    return self.hold("the screen cannot be read".into(), now);
                }
                let Some(&way) = self.ways.get(self.ladder.at()) else {
                    return Err("no way to capture the screen".into());
                };
                match self.build(way) {
                    Ok(source) => {
                        self.retry_at = None;
                        self.source = Some(source);
                        fresh = true;
                    }
                    Err(Fault::Gone(why)) => return Err(why),
                    Err(Fault::Lost(why)) => {
                        log::info!("{} cannot capture the screen: {why}", way.name());
                        if self.ladder.failed(now).is_none() {
                            // None works: from the best again, a little later.
                            self.ladder = Ladder::new(self.ways.len());
                            self.retry_at = Some(now + RETRY);
                            return self.hold(why, now);
                        }
                        continue;
                    }
                }
            }
            let Some(source) = self.source.as_mut() else {
                continue;
            };
            match source.look() {
                Ok(new) => {
                    self.failing_since = None;
                    // Another way, or one built again, has a picture of
                    // its own.
                    return Ok(if new || fresh { Seen::New } else { Seen::Same });
                }
                Err(Fault::Gone(why)) => {
                    self.source = None;
                    return Err(why);
                }
                Err(Fault::Lost(why)) => {
                    let way = source.way();
                    log::info!("{} lost the screen: {why}", way.name());
                    if let Some(last) = self.source.take().and_then(Source::last) {
                        self.held = Some(last);
                    }
                    if self.ladder.lost(now).is_none() {
                        self.ladder = Ladder::new(self.ways.len());
                        self.retry_at = Some(now + RETRY);
                        return self.hold(why, now);
                    }
                }
            }
        }
        self.hold("the screen cannot be read".into(), Instant::now())
    }
}

/// The screen copied with GDI: a monitor, the whole screen, or the part of
/// it a window covers.
struct Gdi {
    target: Target,
    pointer: bool,
    last: Option<Picture>,
}

impl Gdi {
    /// Where on the screen to read, cut to the screen there is.
    fn region(&self) -> Result<(i32, i32, i32, i32), Fault> {
        // SAFETY: plain queries of the system's metrics.
        let (vx, vy, vw, vh) = unsafe {
            (
                GetSystemMetrics(SM_XVIRTUALSCREEN),
                GetSystemMetrics(SM_YVIRTUALSCREEN),
                GetSystemMetrics(SM_CXVIRTUALSCREEN),
                GetSystemMetrics(SM_CYVIRTUALSCREEN),
            )
        };
        let (x, y, w, h) = match &self.target {
            Target::Screen | Target::Portal => (vx, vy, vw, vh),
            Target::Monitor {
                x,
                y,
                width,
                height,
                ..
            } => (
                i32::from(*x),
                i32::from(*y),
                i32::from(*width),
                i32::from(*height),
            ),
            Target::Window { id, .. } => {
                let mut rect: RECT = unsafe { zeroed() };
                // SAFETY: a window that is gone makes this fail, nothing more.
                if unsafe { GetWindowRect(*id as HWND, &mut rect) } == 0 {
                    return Err(Fault::Gone("the window that was shared is gone".into()));
                }
                (
                    rect.left,
                    rect.top,
                    rect.right.saturating_sub(rect.left),
                    rect.bottom.saturating_sub(rect.top),
                )
            }
        };
        let (x0, y0) = (x.clamp(vx, vx + vw), y.clamp(vy, vy + vh));
        let (x1, y1) = (
            x.saturating_add(w).clamp(vx, vx + vw),
            y.saturating_add(h).clamp(vy, vy + vh),
        );
        let (w, h) = (x1 - x0, y1 - y0);
        if w < 2 || h < 2 || w as u32 > MAX_DIMENSION || h as u32 > MAX_DIMENSION {
            // A window moved off the screen or made small may come back.
            return Err(Fault::Lost(format!(
                "a screen of {w}x{h} cannot be captured"
            )));
        }
        Ok((x0, y0, w, h))
    }

    /// Reads all of it, and compares it with what was there.
    fn look(&mut self) -> Result<bool, Fault> {
        let (x, y, w, h) = self.region()?;
        let mut bgra = vec![0u8; w as usize * h as usize * 4];
        // SAFETY: every handle made here is released here; the buffer has
        // room for exactly the rows GetDIBits is asked for.
        unsafe {
            let screen = GetDC(null_mut());
            if screen.is_null() {
                return Err(Fault::lost("no screen to read"));
            }
            let memory = CreateCompatibleDC(screen);
            let bitmap = CreateCompatibleBitmap(screen, w, h);
            let old = SelectObject(memory, bitmap as _);
            let copied = BitBlt(memory, 0, 0, w, h, screen, x, y, SRCCOPY | CAPTUREBLT);
            if self.pointer {
                let mut cursor: CURSORINFO = zeroed();
                cursor.cbSize = size_of::<CURSORINFO>() as u32;
                if GetCursorInfo(&mut cursor) != 0 && cursor.flags & CURSOR_SHOWING != 0 {
                    // The position is the pointer's hot spot; the icon is
                    // drawn from its top left.
                    let mut icon: ICONINFO = zeroed();
                    let (hx, hy) = if GetIconInfo(cursor.hCursor, &mut icon) != 0 {
                        if !icon.hbmMask.is_null() {
                            DeleteObject(icon.hbmMask as _);
                        }
                        if !icon.hbmColor.is_null() {
                            DeleteObject(icon.hbmColor as _);
                        }
                        (icon.xHotspot as i32, icon.yHotspot as i32)
                    } else {
                        (0, 0)
                    };
                    DrawIconEx(
                        memory,
                        cursor.ptScreenPos.x - x - hx,
                        cursor.ptScreenPos.y - y - hy,
                        cursor.hCursor,
                        0,
                        0,
                        0,
                        null_mut(),
                        DI_NORMAL,
                    );
                }
            }
            let mut info: BITMAPINFO = zeroed();
            info.bmiHeader = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                // Negative: rows from the top.
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..zeroed()
            };
            let rows = GetDIBits(
                memory,
                bitmap,
                0,
                h as u32,
                bgra.as_mut_ptr() as *mut c_void,
                &mut info,
                DIB_RGB_COLORS,
            );
            SelectObject(memory, old);
            DeleteObject(bitmap as _);
            DeleteDC(memory);
            ReleaseDC(null_mut(), screen);
            // Fails while another desktop is shown (a prompt, the lock
            // screen): lost, not gone.
            if copied == 0 || rows != h {
                return Err(Fault::lost("the screen could not be read"));
            }
        }
        for pixel in bgra.as_chunks_mut::<4>().0 {
            pixel[3] = 255;
        }
        let picture = Picture {
            width: w as u32,
            height: h as u32,
            bgra,
        };
        let changed = self.last.as_ref() != Some(&picture);
        self.last = Some(picture);
        Ok(changed)
    }
}

/// Lets the system's COM run on any thread of this process (the
/// multithreaded apartment), once: Windows.Graphics.Capture and the
/// process loopback need it, and the share's thread is not one that
/// initialised COM.
fn com() {
    use std::sync::OnceLock;
    static DONE: OnceLock<()> = OnceLock::new();
    DONE.get_or_init(|| {
        // SAFETY: no arguments; the usage it takes is kept for the process.
        if let Err(e) = unsafe { windows::Win32::System::Com::CoIncrementMTAUsage() } {
            log::info!("COM: {e}");
        }
    });
}
