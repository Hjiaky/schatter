//! Reading this machine's screen on Windows, with GDI: all of it, one
//! monitor, or one window, with the pointer drawn in if one wants. The same
//! interface as the X11 capture (`capture.rs`).
//!
//! Never run by its author: written against the Windows API and checked by
//! the compiler only (see `native/RELEASE.md`).

use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, RECT, TRUE};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleBitmap,
    CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject, EnumDisplayMonitors, GetDC,
    GetDIBits, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, ReleaseDC, SRCCOPY, SelectObject,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CURSOR_SHOWING, CURSORINFO, DI_NORMAL, DrawIconEx, EnumWindows, GetCursorInfo,
    GetSystemMetrics, GetWindowRect, GetWindowTextW, IsWindowVisible, SM_CXVIRTUALSCREEN,
    SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
};

use crate::{MAX_DIMENSION, Picture};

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
        for (i, r) in monitors.into_iter().take(16).enumerate() {
            out.push(Target::Monitor {
                n: i as u32 + 1,
                x: r.left.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
                y: r.top.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
                width: (r.right - r.left).clamp(0, u16::MAX as i32) as u16,
                height: (r.bottom - r.top).clamp(0, u16::MAX as i32) as u16,
            });
        }
    }
    out.extend(
        windows()
            .into_iter()
            .take(64)
            .map(|(id, title)| Target::Window { id, title }),
    );
    out
}

fn monitors() -> Vec<RECT> {
    unsafe extern "system" fn each(monitor: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
        // SAFETY: `data` is the vector passed below, alive for the call.
        let found = unsafe { &mut *(data as *mut Vec<RECT>) };
        let mut info: MONITORINFO = unsafe { zeroed() };
        info.cbSize = size_of::<MONITORINFO>() as u32;
        if unsafe { GetMonitorInfoW(monitor, &mut info) } != 0 && found.len() < 16 {
            found.push(info.rcMonitor);
        }
        TRUE
    }
    let mut found: Vec<RECT> = Vec::new();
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

fn windows() -> Vec<(isize, String)> {
    unsafe extern "system" fn each(hwnd: HWND, data: LPARAM) -> BOOL {
        // SAFETY: `data` is the vector passed below, alive for the call.
        let found = unsafe { &mut *(data as *mut Vec<(isize, String)>) };
        if unsafe { IsWindowVisible(hwnd) } == 0 || found.len() >= 64 {
            return TRUE;
        }
        let mut text = [0u16; 128];
        let n = unsafe { GetWindowTextW(hwnd, text.as_mut_ptr(), text.len() as i32) };
        if n > 0 {
            let title: String = String::from_utf16_lossy(&text[..n as usize])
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

pub struct Capturer {
    target: Target,
    pointer: bool,
    region: (i32, i32, i32, i32),
}

impl Capturer {
    pub fn new() -> Result<Self, String> {
        let mut capturer = Self {
            target: Target::Screen,
            pointer: false,
            region: (0, 0, 0, 0),
        };
        capturer.measure()?;
        Ok(capturer)
    }

    /// As on X11 (`capture.rs`): what is not there fails, and is never the
    /// whole screen in its place.
    pub fn aim(&mut self, target: &str, pointer: bool) -> Result<(), String> {
        self.target = choose(targets(), target)?;
        self.pointer = pointer;
        Ok(())
    }

    pub fn size(&self) -> (u32, u32) {
        (self.region.2 as u32, self.region.3 as u32)
    }

    fn measure(&mut self) -> Result<(), String> {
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
                    return Err("the window that was shared is gone".into());
                }
                (
                    rect.left,
                    rect.top,
                    rect.right - rect.left,
                    rect.bottom - rect.top,
                )
            }
        };
        // Cut to the screen there is.
        let (x0, y0) = (x.clamp(vx, vx + vw), y.clamp(vy, vy + vh));
        let (x1, y1) = ((x + w).clamp(vx, vx + vw), (y + h).clamp(vy, vy + vh));
        let (w, h) = (x1 - x0, y1 - y0);
        if w < 2 || h < 2 || w as u32 > MAX_DIMENSION || h as u32 > MAX_DIMENSION {
            return Err(format!("a screen of {w}x{h} cannot be captured"));
        }
        self.region = (x0, y0, w, h);
        Ok(())
    }

    /// What is shared now. Alpha is forced to 255.
    pub fn grab(&mut self) -> Result<Picture, String> {
        self.measure()?;
        let (x, y, w, h) = self.region;
        let mut bgra = vec![0u8; w as usize * h as usize * 4];
        // SAFETY: every handle made here is released here; the buffer has
        // room for exactly the rows GetDIBits is asked for.
        unsafe {
            let screen = GetDC(null_mut());
            if screen.is_null() {
                return Err("no screen to read".into());
            }
            let memory = CreateCompatibleDC(screen);
            let bitmap = CreateCompatibleBitmap(screen, w, h);
            let old = SelectObject(memory, bitmap as _);
            let copied = BitBlt(memory, 0, 0, w, h, screen, x, y, SRCCOPY | CAPTUREBLT);
            if self.pointer {
                let mut cursor: CURSORINFO = zeroed();
                cursor.cbSize = size_of::<CURSORINFO>() as u32;
                if GetCursorInfo(&mut cursor) != 0 && cursor.flags & CURSOR_SHOWING != 0 {
                    DrawIconEx(
                        memory,
                        cursor.ptScreenPos.x - x,
                        cursor.ptScreenPos.y - y,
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
            if copied == 0 || rows != h {
                return Err("the screen could not be read".into());
            }
        }
        for pixel in bgra.chunks_exact_mut(4) {
            pixel[3] = 255;
        }
        Ok(Picture {
            width: w as u32,
            height: h as u32,
            bgra,
        })
    }
}
