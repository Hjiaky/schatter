//! Reading this machine's screen from an X11 server: all of it, one
//! monitor, or one window, with the pointer drawn in if one wants.

use x11rb::connection::Connection;
use x11rb::protocol::shm::ConnectionExt as _;
use x11rb::protocol::xfixes::ConnectionExt as _;
use x11rb::protocol::xproto::{
    AtomEnum, ConnectionExt, ImageFormat, ImageOrder, VisualClass, Window,
};
use x11rb::rust_connection::RustConnection;

use crate::{MAX_DIMENSION, Picture};

/// What can be shared: the whole screen, a monitor, a window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Screen,
    /// The `n`th monitor (from 1), and its place on the screen.
    Monitor {
        n: u32,
        x: i16,
        y: i16,
        width: u16,
        height: u16,
    },
    /// A window, by its id and title.
    Window {
        id: u32,
        title: String,
    },
    /// What the desktop's portal lets the person choose (Wayland).
    Portal,
}

impl Target {
    /// How it is kept in the settings: `screen`, `monitor:<n>`,
    /// `window:<id>`.
    pub fn key(&self) -> String {
        match self {
            Target::Screen => "screen".into(),
            Target::Monitor { n, .. } => format!("monitor:{n}"),
            Target::Window { id, .. } => format!("window:{id}"),
            Target::Portal => "portal".into(),
        }
    }
}

/// What there is to share right now. Looked at again at most every two
/// seconds; a display that cannot be reached gives the whole screen only.
pub fn targets() -> Vec<Target> {
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};
    static KNOWN: OnceLock<Mutex<(Vec<Target>, Option<Instant>)>> = OnceLock::new();
    let known = KNOWN.get_or_init(|| Mutex::new((Vec::new(), None)));
    let mut known = known.lock().unwrap_or_else(|e| e.into_inner());
    if known
        .1
        .is_none_or(|at| at.elapsed() > Duration::from_secs(2))
    {
        known.0 = look().unwrap_or_else(|_| vec![Target::Screen]);
        known.1 = Some(Instant::now());
    }
    known.0.clone()
}

/// The target of `key` among `there`: `screen` (or nothing chosen) is the
/// whole screen; anything else must be there, or it is an error, never the
/// whole screen in its place.
pub fn choose(there: Vec<Target>, key: &str) -> Result<Target, String> {
    if key.is_empty() || key == "screen" {
        return Ok(Target::Screen);
    }
    there
        .into_iter()
        .find(|t| t.key() == key)
        .ok_or_else(|| "what was chosen to share is not there".into())
}

fn look() -> Result<Vec<Target>, String> {
    // Under Wayland the desktop asks: X11 sees only what runs on XWayland.
    if crate::wayland::is_wayland() {
        return Ok(vec![Target::Portal]);
    }
    if std::env::var_os("DISPLAY").is_none_or(|d| d.is_empty()) {
        return Ok(vec![Target::Screen]);
    }
    let (conn, number) = RustConnection::connect(None).map_err(|e| e.to_string())?;
    let root = conn.setup().roots.get(number).ok_or("no screen")?.root;
    let mut out = vec![Target::Screen];
    use x11rb::protocol::randr::ConnectionExt as _;
    if let Ok(cookie) = conn.randr_get_monitors(root, true)
        && let Ok(reply) = cookie.reply()
        && reply.monitors.len() > 1
    {
        for (i, m) in reply.monitors.iter().take(16).enumerate() {
            out.push(Target::Monitor {
                n: i as u32 + 1,
                x: m.x,
                y: m.y,
                width: m.width,
                height: m.height,
            });
        }
    }
    let atom = |name: &str| -> Option<u32> {
        Some(
            conn.intern_atom(false, name.as_bytes())
                .ok()?
                .reply()
                .ok()?
                .atom,
        )
    };
    if let (Some(list), Some(name), Some(utf8)) = (
        atom("_NET_CLIENT_LIST"),
        atom("_NET_WM_NAME"),
        atom("UTF8_STRING"),
    ) && let Ok(cookie) = conn.get_property(false, root, list, AtomEnum::WINDOW, 0, 256)
        && let Ok(reply) = cookie.reply()
        && let Some(windows) = reply.value32()
    {
        for id in windows.take(64) {
            let title = conn
                .get_property(false, id, name, utf8, 0, 64)
                .ok()
                .and_then(|c| c.reply().ok())
                .map(|r| String::from_utf8_lossy(&r.value).into_owned())
                .filter(|t| !t.trim().is_empty());
            if let Some(title) = title {
                out.push(Target::Window {
                    id,
                    title: title.chars().filter(|c| !c.is_control()).take(80).collect(),
                });
            }
        }
    }
    Ok(out)
}

/// Memory this program and the X server both see: the server writes the
/// screen into it, which saves sending every picture through the socket.
struct Shared {
    /// The name the X server knows it by.
    seg: u32,
    at: *mut u8,
    len: usize,
}

// SAFETY: the memory is this object's alone on this side, and only read.
unsafe impl Send for Shared {}

impl Shared {
    /// `len` bytes, or `None` where the server and this program do not
    /// share memory (another machine, a server without MIT-SHM, a refusal).
    fn new(connection: &RustConnection, len: usize) -> Option<Self> {
        connection.shm_query_version().ok()?.reply().ok()?;
        // SAFETY: plain system calls; every result is checked, and the
        // memory is marked to go away with its last user right after both
        // sides hold it, so that nothing is left behind if this program dies.
        unsafe {
            let id = libc::shmget(libc::IPC_PRIVATE, len, libc::IPC_CREAT | 0o600);
            if id < 0 {
                return None;
            }
            let at = libc::shmat(id, std::ptr::null(), 0);
            if at as isize == -1 {
                libc::shmctl(id, libc::IPC_RMID, std::ptr::null_mut());
                return None;
            }
            let seg = connection.generate_id().ok();
            let attached = seg.is_some_and(|seg| {
                connection
                    .shm_attach(seg, id as u32, false)
                    .ok()
                    .is_some_and(|cookie| cookie.check().is_ok())
            });
            libc::shmctl(id, libc::IPC_RMID, std::ptr::null_mut());
            match (seg, attached) {
                (Some(seg), true) => Some(Self {
                    seg,
                    at: at.cast(),
                    len,
                }),
                _ => {
                    libc::shmdt(at);
                    None
                }
            }
        }
    }

    /// The first `out.len()` bytes, if there are that many.
    fn read(&self, out: &mut [u8]) -> bool {
        if out.len() > self.len {
            return false;
        }
        // SAFETY: `at` is `len` bytes of attached memory, `out` is not part
        // of it. The server writes there only while it answers a request of
        // this connection, and that answer has been read.
        unsafe { std::ptr::copy_nonoverlapping(self.at, out.as_mut_ptr(), out.len()) };
        true
    }

    fn close(self, connection: &RustConnection) {
        let _ = connection.shm_detach(self.seg);
        let _ = connection.flush();
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        // SAFETY: attached in `new`, detached once.
        unsafe { libc::shmdt(self.at.cast()) };
    }
}

/// The whole X11 screen (root window of the default screen of `$DISPLAY`).
///
/// The server writes each picture into memory it shares with this program
/// (MIT-SHM); where it cannot (a display on another machine), each grab is
/// a plain `GetImage` request and the pixels come over its socket. The
/// screen has to have the usual layout: a TrueColor visual of depth 24 or 32
/// with 32 bits per pixel stored as B G R X.
pub struct Capturer {
    connection: RustConnection,
    root: Window,
    width: u32,
    height: u32,
    /// What part of the screen is read: x, y, width, height.
    region: (i16, i16, u16, u16),
    target: Target,
    pointer: bool,
    /// Room for the whole screen, where memory is shared; `None` after it
    /// failed once, and then for good.
    shared: Option<Shared>,
    /// Whether sharing memory is still to be tried.
    try_shared: bool,
}

impl Capturer {
    /// Whether the last picture came through shared memory.
    pub fn shared(&self) -> bool {
        self.shared.is_some()
    }

    /// The region as the server writes it into shared memory, or `None`
    /// where that does not work (and is then not tried again).
    fn grab_shared(&mut self) -> Option<Vec<u8>> {
        let len = self.width as usize * self.height as usize * 4;
        if self.shared.as_ref().is_some_and(|s| s.len < len) {
            // The screen grew: room for the new one.
            if let Some(old) = self.shared.take() {
                old.close(&self.connection);
            }
            self.try_shared = true;
        }
        if self.shared.is_none() && std::mem::take(&mut self.try_shared) {
            // Room for the whole screen, so that a window or monitor that
            // changes its size needs no new memory.
            let geometry = self.connection.get_geometry(self.root).ok()?.reply().ok()?;
            let whole = usize::from(geometry.width) * usize::from(geometry.height) * 4;
            self.shared = Shared::new(&self.connection, whole.max(len));
        }
        let shared = self.shared.as_ref()?;
        let reply = self
            .connection
            .shm_get_image(
                self.root,
                self.region.0,
                self.region.1,
                self.region.2,
                self.region.3,
                !0,
                ImageFormat::Z_PIXMAP.into(),
                shared.seg,
                0,
            )
            .ok()
            .and_then(|cookie| cookie.reply().ok());
        let mut bgra = vec![0u8; len];
        let read = reply.is_some_and(|r| r.size as usize == len) && shared.read(&mut bgra);
        if !read {
            if let Some(old) = self.shared.take() {
                old.close(&self.connection);
            }
            return None;
        }
        Some(bgra)
    }

    /// Connects to the X server named by `$DISPLAY`. `Err` with a plain
    /// reason when there is no display, or when its screen is laid out in a
    /// way this cannot read.
    pub fn new() -> Result<Self, String> {
        if std::env::var_os("DISPLAY").is_none_or(|d| d.is_empty()) {
            return Err("no X display (DISPLAY is not set)".into());
        }
        let (connection, number) = RustConnection::connect(None)
            .map_err(|e| format!("cannot connect to the X display: {e}"))?;
        let setup = connection.setup();
        let screen = setup
            .roots
            .get(number)
            .ok_or("the X display has no such screen")?;
        let depth = screen.root_depth;
        let visual = screen
            .allowed_depths
            .iter()
            .flat_map(|d| &d.visuals)
            .find(|v| v.visual_id == screen.root_visual)
            .ok_or("the X screen does not describe its visual")?;
        let bits_per_pixel = setup
            .pixmap_formats
            .iter()
            .find(|f| f.depth == depth)
            .map(|f| f.bits_per_pixel);
        let usual = (depth == 24 || depth == 32)
            && bits_per_pixel == Some(32)
            && setup.image_byte_order == ImageOrder::LSB_FIRST
            && matches!(
                visual.class,
                VisualClass::TRUE_COLOR | VisualClass::DIRECT_COLOR
            )
            && visual.red_mask == 0x00ff_0000
            && visual.green_mask == 0x0000_ff00
            && visual.blue_mask == 0x0000_00ff;
        if !usual {
            return Err(format!(
                "the X screen has a layout that cannot be captured (depth {depth}, {} bits per \
                 pixel, visual class {}, masks {:06x} {:06x} {:06x})",
                bits_per_pixel.unwrap_or(0),
                u8::from(visual.class),
                visual.red_mask,
                visual.green_mask,
                visual.blue_mask
            ));
        }
        let (root, width, height) = (
            screen.root,
            screen.width_in_pixels as u32,
            screen.height_in_pixels as u32,
        );
        let mut capturer = Self {
            connection,
            root,
            width,
            height,
            region: (0, 0, width as u16, height as u16),
            target: Target::Screen,
            pointer: false,
            shared: None,
            try_shared: true,
        };
        capturer.measure()?;
        Ok(capturer)
    }

    /// From now on reads `target` (its key, as [`Target::key`] makes it),
    /// with the pointer or not. What is not there fails: it is never the
    /// whole screen in its place.
    pub fn aim(&mut self, target: &str, pointer: bool) -> Result<(), String> {
        self.target = choose(targets(), target)?;
        self.pointer = pointer
            && self
                .connection
                .xfixes_query_version(4, 0)
                .ok()
                .and_then(|c| c.reply().ok())
                .is_some();
        Ok(())
    }

    /// The size of the screen as of the last [`Capturer::grab`] (or of
    /// [`Capturer::new`]). It can be odd, and it changes when the screen's
    /// resolution does.
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Asks the server how large the root window is now.
    fn measure(&mut self) -> Result<(), String> {
        let geometry = self
            .connection
            .get_geometry(self.root)
            .map_err(|e| format!("lost the X display: {e}"))?
            .reply()
            .map_err(|e| format!("cannot measure the screen: {e}"))?;
        let (width, height) = (geometry.width as u32, geometry.height as u32);
        if width == 0 || height == 0 || width > MAX_DIMENSION || height > MAX_DIMENSION {
            return Err(format!("a screen of {width}x{height} cannot be captured"));
        }
        let (sw, sh) = (width as i32, height as i32);
        // The part of the screen the target stands on, cut to the screen.
        let (x, y, w, h) = match &self.target {
            Target::Screen | Target::Portal => (0, 0, sw, sh),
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
                let geometry = self
                    .connection
                    .get_geometry(*id)
                    .ok()
                    .and_then(|c| c.reply().ok());
                let at = self
                    .connection
                    .translate_coordinates(*id, self.root, 0, 0)
                    .ok()
                    .and_then(|c| c.reply().ok());
                match (geometry, at) {
                    (Some(g), Some(at)) => (
                        i32::from(at.dst_x),
                        i32::from(at.dst_y),
                        i32::from(g.width),
                        i32::from(g.height),
                    ),
                    // The window is gone: the whole screen is not shown in
                    // its place.
                    _ => return Err("the window that was shared is gone".into()),
                }
            }
        };
        let (x0, y0) = (x.clamp(0, sw), y.clamp(0, sh));
        let (x1, y1) = ((x + w).clamp(0, sw), (y + h).clamp(0, sh));
        let (w, h) = (x1 - x0, y1 - y0);
        if w < 2 || h < 2 {
            return Err("what was shared is not on the screen".into());
        }
        self.region = (x0 as i16, y0 as i16, w as u16, h as u16);
        self.width = w as u32;
        self.height = h as u32;
        Ok(())
    }

    /// Draws the pointer into a picture of the region, where it is.
    fn draw_pointer(&self, bgra: &mut [u8]) {
        let Some(cursor) = self
            .connection
            .xfixes_get_cursor_image()
            .ok()
            .and_then(|c| c.reply().ok())
        else {
            return;
        };
        let (cw, ch) = (i32::from(cursor.width), i32::from(cursor.height));
        if cw <= 0
            || ch <= 0
            || cw > 256
            || ch > 256
            || cursor.cursor_image.len() < (cw * ch) as usize
        {
            return;
        }
        let (rx, ry) = (i32::from(self.region.0), i32::from(self.region.1));
        let left = i32::from(cursor.x) - i32::from(cursor.xhot) - rx;
        let top = i32::from(cursor.y) - i32::from(cursor.yhot) - ry;
        let (w, h) = (self.width as i32, self.height as i32);
        for cy in 0..ch {
            let py = top + cy;
            if !(0..h).contains(&py) {
                continue;
            }
            for cx in 0..cw {
                let px = left + cx;
                if !(0..w).contains(&px) {
                    continue;
                }
                let argb = cursor.cursor_image[(cy * cw + cx) as usize];
                let a = (argb >> 24) & 0xff;
                if a == 0 {
                    continue;
                }
                let at = ((py * w + px) * 4) as usize;
                let Some(pixel) = bgra.get_mut(at..at + 3) else {
                    continue;
                };
                // Premultiplied, as XFixes gives it.
                let src = [argb & 0xff, (argb >> 8) & 0xff, (argb >> 16) & 0xff];
                for (dst, s) in pixel.iter_mut().zip(src) {
                    let d = u32::from(*dst);
                    *dst = (s + d * (255 - a) / 255).min(255) as u8;
                }
            }
        }
    }

    /// The screen now. Alpha is forced to 255.
    pub fn grab(&mut self) -> Result<Picture, String> {
        self.measure()?;
        let mut bgra = match self.grab_shared() {
            Some(bgra) => bgra,
            None => {
                self.connection
                    .get_image(
                        ImageFormat::Z_PIXMAP,
                        self.root,
                        self.region.0,
                        self.region.1,
                        self.region.2,
                        self.region.3,
                        !0,
                    )
                    .map_err(|e| format!("lost the X display: {e}"))?
                    .reply()
                    .map_err(|e| format!("cannot read the screen: {e}"))?
                    .data
            }
        };
        if bgra.len() != self.width as usize * self.height as usize * 4 {
            return Err(format!(
                "the X server sent {} bytes for a screen of {}x{}",
                bgra.len(),
                self.width,
                self.height
            ));
        }
        for pixel in bgra.as_chunks_mut::<4>().0 {
            pixel[3] = 255;
        }
        if self.pointer {
            self.draw_pointer(&mut bgra);
        }
        Ok(Picture {
            width: self.width,
            height: self.height,
            bgra,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // fix-09: R13-2, a target that is not there is never the whole screen.
    #[test]
    fn what_is_not_there_is_not_the_whole_screen() {
        let there = vec![
            Target::Screen,
            Target::Window {
                id: 7,
                title: "notes".into(),
            },
        ];
        assert_eq!(choose(there.clone(), "screen"), Ok(Target::Screen));
        assert_eq!(choose(there.clone(), ""), Ok(Target::Screen));
        assert_eq!(choose(there.clone(), "window:7"), Ok(there[1].clone()));
        for gone in ["window:999", "monitor:2", "portal", "nonsense"] {
            assert!(choose(there.clone(), gone).is_err(), "{gone}");
        }
    }
}
