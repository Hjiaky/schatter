//! Reading this machine's screen on Windows: all of it, one monitor, or one
//! window, with the pointer drawn in if one wants. The same interface as
//! the X11 capture (`capture.rs`).
//!
//! The picture comes from the graphics card where it hands it over
//! (`capture_dxgi.rs`, Desktop Duplication), and from GDI where it does
//! not: a session without a graphics card that duplicates, a monitor that
//! is turned.
//!
//! Never run by its author: written against the Windows API and checked by
//! the compiler only (see `native/RELEASE.md`).

#[path = "capture_dxgi.rs"]
mod dxgi;

use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, RECT, TRUE};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleBitmap,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject,
    EnumDisplayMonitors, GdiFlush, GetDC, GetDIBits, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
    ReleaseDC, SRCCOPY, SelectObject,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CURSOR_SHOWING, CURSORINFO, DI_NORMAL, DrawIconEx, EnumWindows, GWL_EXSTYLE, GetCursorInfo,
    GetIconInfo, GetSystemMetrics, GetWindowLongW, GetWindowRect, GetWindowTextW, HCURSOR,
    ICONINFO, IsIconic, IsWindowVisible, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
    SM_YVIRTUALSCREEN, WS_EX_TOOLWINDOW,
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
        if unsafe { IsWindowVisible(hwnd) } == 0 || found.len() >= 64 || !shown(hwnd) {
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

/// Whether a visible window is one a person would name: not hidden by the
/// system while it says it is visible (a "cloaked" window: one on another
/// virtual desktop, a store app that is suspended), and not a tool window.
fn shown(hwnd: HWND) -> bool {
    let mut cloaked = 0u32;
    // SAFETY: the attribute is a DWORD, and that much room is handed over;
    // a system that does not know it leaves the zero.
    unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED as u32,
            (&raw mut cloaked).cast(),
            size_of::<u32>() as u32,
        );
    }
    // SAFETY: a plain query; a window that is gone gives 0.
    let style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
    cloaked == 0 && style & WS_EX_TOOLWINDOW == 0
}

/// Where a window stands on the screen, as one sees it: without the
/// invisible border Windows keeps around it for resizing, through which
/// what lies beside the window would show. `None`: the window is gone.
fn window_rect(hwnd: HWND) -> Option<RECT> {
    let mut rect: RECT = unsafe { zeroed() };
    // SAFETY: the attribute is a RECT, and that much room is handed over.
    let seen = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS as u32,
            (&raw mut rect).cast(),
            size_of::<RECT>() as u32,
        )
    };
    if seen == 0 && rect.right > rect.left && rect.bottom > rect.top {
        return Some(rect);
    }
    // SAFETY: a window that is gone makes this fail, nothing more.
    (unsafe { GetWindowRect(hwnd, &mut rect) } != 0).then_some(rect)
}

/// The most a pointer is wide and high here; a larger one is cut.
const POINTER: i32 = 128;

/// A pointer as it looks on black and on white, from which follows how it
/// looks on anything: every pointer Windows has (with see-through edges,
/// or one that turns what is under it into its opposite) changes each
/// colour by a straight line.
struct Pointer {
    cursor: HCURSOR,
    hot: (i32, i32),
    /// `POINTER * POINTER` pixels each, B G R X.
    on_black: Vec<u8>,
    on_white: Vec<u8>,
}

impl Pointer {
    /// Draws `cursor` twice with GDI into a small picture of its own.
    fn of(cursor: HCURSOR) -> Option<Self> {
        let len = (POINTER * POINTER * 4) as usize;
        let (mut on_black, mut on_white) = (vec![0u8; len], vec![0u8; len]);
        // SAFETY: every handle made here is released here; `bits` is the
        // picture's own memory of `len` bytes while the bitmap lives.
        unsafe {
            let mut icon: ICONINFO = zeroed();
            if GetIconInfo(cursor, &mut icon) == 0 {
                return None;
            }
            for bitmap in [icon.hbmMask, icon.hbmColor] {
                if !bitmap.is_null() {
                    DeleteObject(bitmap as _);
                }
            }
            let screen = GetDC(null_mut());
            let memory = CreateCompatibleDC(screen);
            let mut info: BITMAPINFO = zeroed();
            info.bmiHeader = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: POINTER,
                biHeight: -POINTER,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..zeroed()
            };
            let mut bits: *mut c_void = null_mut();
            let bitmap = CreateDIBSection(memory, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            let mut drawn = !bitmap.is_null() && !bits.is_null();
            if drawn {
                let old = SelectObject(memory, bitmap as _);
                for (ground, out) in [(0u8, &mut on_black), (255u8, &mut on_white)] {
                    std::ptr::write_bytes(bits.cast::<u8>(), ground, len);
                    drawn &= DrawIconEx(memory, 0, 0, cursor, 0, 0, 0, null_mut(), DI_NORMAL) != 0;
                    GdiFlush();
                    std::ptr::copy_nonoverlapping(bits.cast::<u8>(), out.as_mut_ptr(), len);
                }
                SelectObject(memory, old);
            }
            if !bitmap.is_null() {
                DeleteObject(bitmap as _);
            }
            DeleteDC(memory);
            ReleaseDC(null_mut(), screen);
            drawn.then_some(Self {
                cursor,
                hot: (icon.xHotspot as i32, icon.yHotspot as i32),
                on_black,
                on_white,
            })
        }
    }

    /// Onto a picture of `width` pixels a row, with its tip at `x`, `y`.
    fn draw(&self, bgra: &mut [u8], width: i32, x: i32, y: i32) {
        let (left, top) = (x - self.hot.0, y - self.hot.1);
        let height = bgra.len() as i32 / 4 / width.max(1);
        for cy in 0..POINTER {
            let py = top + cy;
            if !(0..height).contains(&py) {
                continue;
            }
            for cx in 0..POINTER {
                let px = left + cx;
                if !(0..width).contains(&px) {
                    continue;
                }
                let from = ((cy * POINTER + cx) * 4) as usize;
                let to = ((py * width + px) * 4) as usize;
                let (Some(black), Some(white), Some(dst)) = (
                    self.on_black.get(from..from + 3),
                    self.on_white.get(from..from + 3),
                    bgra.get_mut(to..to + 3),
                ) else {
                    continue;
                };
                for ((d, &b), &w) in dst.iter_mut().zip(black).zip(white) {
                    // The line through what it is on black and on white.
                    let (b, w) = (i32::from(b), i32::from(w));
                    *d = (b + (w - b) * i32::from(*d) / 255).clamp(0, 255) as u8;
                }
            }
        }
    }
}

/// All monitors together, as this program is told: x, y, width, height.
fn virtual_screen() -> (i32, i32, i32, i32) {
    // SAFETY: plain queries of the system's metrics.
    unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    }
}

pub struct Capturer {
    target: Target,
    pointer: bool,
    region: (i32, i32, i32, i32),
    /// The monitors as the graphics card hands them over; `None` where it
    /// does not, and then for good.
    duplication: Option<dxgi::Duplication>,
    /// Whether that is still to be tried.
    try_duplication: bool,
    /// The pointer drawn last, kept while it is the same one.
    drawn: Option<Pointer>,
}

impl Capturer {
    pub fn new() -> Result<Self, String> {
        let mut capturer = Self {
            target: Target::Screen,
            pointer: false,
            region: (0, 0, 0, 0),
            duplication: None,
            try_duplication: true,
            drawn: None,
        };
        capturer.measure()?;
        Ok(capturer)
    }

    /// Whether the last picture came from the graphics card (Desktop
    /// Duplication) and not from GDI.
    pub fn shared(&self) -> bool {
        self.duplication.is_some()
    }

    /// The region as the graphics card hands it over, with the pointer
    /// drawn in if wanted; `None` where it does not (and is then not
    /// asked again).
    fn grab_duplicated(&mut self) -> Option<Vec<u8>> {
        if self.duplication.is_none() && std::mem::take(&mut self.try_duplication) {
            // The graphics card counts in the monitors' own pixels. A
            // program Windows scales (one that has not said it minds the
            // monitors' scale) is told other numbers for the same screen,
            // and what it then cut out would be another part: GDI for it.
            self.duplication = dxgi::Duplication::new().filter(|d| d.bounds() == virtual_screen());
        }
        let Some(mut bgra) = self.duplication.as_mut()?.grab(self.region) else {
            self.duplication = None;
            return None;
        };
        if self.pointer {
            let mut cursor: CURSORINFO = unsafe { zeroed() };
            cursor.cbSize = size_of::<CURSORINFO>() as u32;
            // SAFETY: a plain query into a structure of the size it names.
            let showing = unsafe { GetCursorInfo(&mut cursor) } != 0
                && cursor.flags & CURSOR_SHOWING != 0
                && !cursor.hCursor.is_null();
            if showing {
                if self
                    .drawn
                    .as_ref()
                    .is_none_or(|p| p.cursor != cursor.hCursor)
                {
                    self.drawn = Pointer::of(cursor.hCursor);
                }
                if let Some(pointer) = &self.drawn {
                    pointer.draw(
                        &mut bgra,
                        self.region.2,
                        cursor.ptScreenPos.x - self.region.0,
                        cursor.ptScreenPos.y - self.region.1,
                    );
                }
            }
        }
        Some(bgra)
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
        let (vx, vy, vw, vh) = virtual_screen();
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
                // SAFETY: a plain query; a window that is gone is not iconic.
                if unsafe { IsIconic(*id as HWND) } != 0 {
                    return Err("the window that was shared is minimised".into());
                }
                let Some(rect) = window_rect(*id as HWND) else {
                    return Err("the window that was shared is gone".into());
                };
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
        if let Some(mut bgra) = self.grab_duplicated() {
            for pixel in bgra.chunks_exact_mut(4) {
                pixel[3] = 255;
            }
            return Ok(Picture {
                width: w as u32,
                height: h as u32,
                bgra,
            });
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A pointer whose pixels are, from the left: not there, solid red,
    /// half a white, and one that turns what is under it into its opposite
    /// (as the text pointer does). Each comes out as Windows would draw it.
    #[test]
    fn a_pointer_is_drawn_as_it_looks_on_any_ground() {
        let len = (POINTER * POINTER * 4) as usize;
        let mut pointer = Pointer {
            cursor: null_mut(),
            hot: (1, 0),
            on_black: vec![0; len],
            on_white: vec![255; len],
        };
        // B G R of each pixel on black and on white.
        let kinds: [([u8; 3], [u8; 3]); 3] = [
            ([0, 0, 255], [0, 0, 255]),
            ([128, 128, 128], [255, 255, 255]),
            ([255, 255, 255], [0, 0, 0]),
        ];
        for (i, (black, white)) in kinds.iter().enumerate() {
            let at = (i + 1) * 4;
            pointer.on_black[at..at + 3].copy_from_slice(black);
            pointer.on_white[at..at + 3].copy_from_slice(white);
        }
        // A row of eight pixels of one colour, the pointer's tip on the
        // third: its first pixel lands on the second.
        let ground = [40u8, 100, 200, 255];
        let mut row: Vec<u8> = ground.repeat(8);
        pointer.draw(&mut row, 8, 2, 0);
        let px = |i: usize| &row[i * 4..i * 4 + 4];
        assert_eq!(px(0), ground, "left of the pointer");
        assert_eq!(px(1), ground, "a pixel that is not there");
        assert_eq!(px(2), [0, 0, 255, 255], "solid");
        assert_eq!(px(3), [147, 177, 227, 255], "half a white");
        assert_eq!(px(4), [215, 155, 55, 255], "the opposite");
        assert_eq!(px(5), ground, "right of what was drawn");
        // Off the picture on every side: nothing is written out of it.
        for (x, y) in [(-500, 0), (500, 0), (0, -500), (0, 500), (7, 0)] {
            let mut row: Vec<u8> = ground.repeat(8);
            pointer.draw(&mut row, 8, x, y);
            assert_eq!(row.len(), 32);
        }
        pointer.draw(&mut [], 0, 0, 0);
    }
}
