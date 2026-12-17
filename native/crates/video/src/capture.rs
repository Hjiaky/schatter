//! Reading this machine's screen from an X11 server: all of it, one
//! monitor, or one window, with the pointer drawn in if one wants.

use std::time::{Duration, Instant};

use x11rb::NONE;
use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::damage::{ConnectionExt as _, ReportLevel};
use x11rb::protocol::shm::ConnectionExt as _;
use x11rb::protocol::xfixes::{ConnectionExt as _, CursorNotifyMask};
use x11rb::protocol::xproto::{
    AtomEnum, ConnectionExt, ImageFormat, ImageOrder, Rectangle, VisualClass, Window,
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

    /// The first `len` bytes, if there are that many.
    fn bytes(&self, len: usize) -> Option<&[u8]> {
        if len > self.len {
            return None;
        }
        // SAFETY: `at` is `self.len` bytes of attached memory, which lives
        // as long as `self`. The server writes there only while it answers
        // a request of this connection, and that answer has been read; the
        // next request is made through `&mut Capturer`, which this borrow
        // of a field of it outlives not.
        Some(unsafe { std::slice::from_raw_parts(self.at, len) })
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

/// What the X server says was drawn on the screen (the Damage extension):
/// an object that gathers it, and a region it is moved into to be read.
struct Watch {
    damage: u32,
    parts: u32,
}

impl Watch {
    /// `None` where the server has no Damage, or no XFixes 2 for its
    /// regions: then every look reads all that is shared.
    fn new(connection: &RustConnection, root: Window) -> Option<Self> {
        let xfixes = connection.xfixes_query_version(5, 0).ok()?.reply().ok()?;
        if xfixes.major_version < 2 {
            return None;
        }
        connection.damage_query_version(1, 1).ok()?.reply().ok()?;
        let parts = connection.generate_id().ok()?;
        connection
            .xfixes_create_region(parts, &[])
            .ok()?
            .check()
            .ok()?;
        let damage = connection.generate_id().ok();
        let created = damage.is_some_and(|damage| {
            connection
                .damage_create(damage, root, ReportLevel::NON_EMPTY)
                .ok()
                .is_some_and(|cookie| cookie.check().is_ok())
        });
        match damage {
            Some(damage) if created => Some(Self { damage, parts }),
            _ => {
                let _ = connection.xfixes_destroy_region(parts);
                None
            }
        }
    }
}

/// A rectangle inside what is shared, in its pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Part {
    x: usize,
    y: usize,
    width: usize,
    height: usize,
}

impl Part {
    /// What of `rect` (on the screen) lies in `region` (x, y, width,
    /// height, on the screen), if anything does.
    fn within(rect: &Rectangle, region: (i16, i16, u16, u16)) -> Option<Self> {
        let (rx, ry) = (i32::from(region.0), i32::from(region.1));
        let (rw, rh) = (i32::from(region.2), i32::from(region.3));
        let x0 = (i32::from(rect.x) - rx).clamp(0, rw);
        let y0 = (i32::from(rect.y) - ry).clamp(0, rh);
        let x1 = (i32::from(rect.x) + i32::from(rect.width) - rx).clamp(0, rw);
        let y1 = (i32::from(rect.y) + i32::from(rect.height) - ry).clamp(0, rh);
        (x1 > x0 && y1 > y0).then(|| Self {
            x: x0 as usize,
            y: y0 as usize,
            width: (x1 - x0) as usize,
            height: (y1 - y0) as usize,
        })
    }
}

/// The most rectangles of a damaged region read one by one; more are read
/// as the one rectangle around them all.
const MOST_PARTS: usize = 16;

/// How often all that is shared is read again, whatever the server said
/// was drawn: what a server leaves out of its damage (a video overlay, a
/// driver's own drawing) is on the screen a second later at the latest.
/// The share sends a still screen once a second anyway.
const WHOLE_EVERY: Duration = Duration::from_secs(1);

/// One row of B G R X pixels from the server into a picture, alpha made
/// 255 on the way: one pass for both. Not zero when a pixel differs from
/// what was there.
fn copy_row(from: &[u8], into: &mut [u8]) -> u32 {
    let mut differ = 0;
    for (s, d) in from
        .as_chunks::<4>()
        .0
        .iter()
        .zip(into.as_chunks_mut::<4>().0)
    {
        let pixel = u32::from_le_bytes(*s) | 0xff00_0000;
        differ |= pixel ^ u32::from_le_bytes(*d);
        *d = pixel.to_le_bytes();
    }
    differ
}

/// `part`'s rows, one after the other in `from`, into `into`, a picture
/// `width` pixels wide: whether anything changed, or `None` where the
/// sizes do not add up (and nothing was written).
fn copy_part(from: &[u8], into: &mut [u8], width: usize, part: Part) -> Option<bool> {
    if part.width == 0 || part.height == 0 {
        return Some(false);
    }
    let row = part.width.checked_mul(4)?;
    let rows = from.get(..row.checked_mul(part.height)?)?;
    let last = (part.y + part.height - 1)
        .checked_mul(width)?
        .checked_add(part.x + part.width)?
        .checked_mul(4)?;
    if part.x + part.width > width || last > into.len() {
        return None;
    }
    let mut differ = 0;
    for (y, from) in rows.chunks_exact(row).enumerate() {
        let at = ((part.y + y) * width + part.x) * 4;
        differ |= copy_row(from, &mut into[at..at + row]);
    }
    Some(differ != 0)
}

/// The pointer's picture, as XFixes gives it: premultiplied A R G B.
struct Cursor {
    serial: u32,
    width: usize,
    height: usize,
    xhot: i32,
    yhot: i32,
    argb: Vec<u32>,
}

/// What lies under the pointer where it was drawn, to be put back before
/// the next look: the pixels of `part`, row after row.
#[derive(Default)]
struct Under {
    part: Option<Part>,
    bgra: Vec<u8>,
}

/// The whole X11 screen (root window of the default screen of `$DISPLAY`).
///
/// The server writes each picture into memory it shares with this program
/// (MIT-SHM); where it cannot (a display on another machine), each grab is
/// a plain `GetImage` request and the pixels come over its socket. The
/// screen has to have the usual layout: a TrueColor visual of depth 24 or 32
/// with 32 bits per pixel stored as B G R X.
///
/// What was read is kept, and where the server says what was drawn since
/// (Damage), a look reads only that: nothing at all when nothing was.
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
    /// What the server says was drawn; `None` where it cannot say.
    watch: Option<Watch>,
    try_watch: bool,
    /// The screen as of the last look, with the pointer drawn in if it is
    /// shared.
    picture: Picture,
    /// The region `picture` shows, once all of it was read, and when that
    /// was.
    kept: Option<((i16, i16, u16, u16), Instant)>,
    /// The pointer's picture, and whether the server tells when it changes
    /// (else it is asked for at every look).
    cursor: Option<Cursor>,
    cursor_told: bool,
    cursor_stale: bool,
    /// Where the pointer was drawn into `picture` (its top left corner in
    /// the region) and which picture of it, and what it covers.
    drawn: Option<(i32, i32, u32)>,
    under: Under,
}

impl Capturer {
    /// Whether the last picture came through shared memory.
    pub fn shared(&self) -> bool {
        self.shared.is_some()
    }

    /// Whether the server says what was drawn, so that a look at a screen
    /// that did not change reads nothing.
    pub fn watched(&self) -> bool {
        self.watch.is_some()
    }

    /// `part` of the region into the kept picture, through shared memory
    /// where that works (and is then not tried again where it did not),
    /// else through the socket. Whether a pixel changed.
    fn read(&mut self, part: Part) -> Result<bool, String> {
        let region_len = usize::from(self.region.2) * usize::from(self.region.3) * 4;
        if self.shared.as_ref().is_some_and(|s| s.len < region_len) {
            // The screen grew: room for the new one.
            if let Some(old) = self.shared.take() {
                old.close(&self.connection);
            }
            self.try_shared = true;
        }
        if self.shared.is_none() && std::mem::take(&mut self.try_shared) {
            // Room for the whole screen, so that a window or monitor that
            // changes its size needs no new memory.
            let whole = self
                .connection
                .get_geometry(self.root)
                .ok()
                .and_then(|c| c.reply().ok())
                .map_or(0, |g| usize::from(g.width) * usize::from(g.height) * 4);
            self.shared = Shared::new(&self.connection, whole.max(region_len));
        }
        // What the server is asked for: the part, where it is on the screen.
        let (x, y) = (
            i32::from(self.region.0) + part.x as i32,
            i32::from(self.region.1) + part.y as i32,
        );
        let (Ok(x), Ok(y), Ok(w), Ok(h)) = (
            i16::try_from(x),
            i16::try_from(y),
            u16::try_from(part.width),
            u16::try_from(part.height),
        ) else {
            return Err("a part of the screen out of range".into());
        };
        let len = part.width * part.height * 4;
        let width = self.width as usize;
        if let Some(shared) = &self.shared {
            let reply = self
                .connection
                .shm_get_image(
                    self.root,
                    x,
                    y,
                    w,
                    h,
                    !0,
                    ImageFormat::Z_PIXMAP.into(),
                    shared.seg,
                    0,
                )
                .ok()
                .and_then(|cookie| cookie.reply().ok());
            let copied = reply
                .filter(|r| r.size as usize == len)
                .and_then(|_| shared.bytes(len))
                .and_then(|from| copy_part(from, &mut self.picture.bgra, width, part));
            match copied {
                Some(changed) => return Ok(changed),
                None => {
                    if let Some(old) = self.shared.take() {
                        old.close(&self.connection);
                    }
                }
            }
        }
        let data = self
            .connection
            .get_image(ImageFormat::Z_PIXMAP, self.root, x, y, w, h, !0)
            .map_err(|e| format!("lost the X display: {e}"))?
            .reply()
            .map_err(|e| format!("cannot read the screen: {e}"))?
            .data;
        if data.len() != len {
            return Err(format!(
                "the X server sent {} bytes for {}x{} pixels",
                data.len(),
                part.width,
                part.height
            ));
        }
        copy_part(&data, &mut self.picture.bgra, width, part)
            .ok_or_else(|| "a part of the screen out of range".into())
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
            watch: None,
            try_watch: true,
            picture: Picture {
                width: 0,
                height: 0,
                bgra: Vec::new(),
            },
            kept: None,
            cursor: None,
            cursor_told: false,
            cursor_stale: true,
            drawn: None,
            under: Under::default(),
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
        // The server tells when the pointer's picture changes; where it
        // does not, the picture is asked for at every look.
        self.cursor_told = self.pointer
            && self
                .connection
                .xfixes_select_cursor_input(self.root, CursorNotifyMask::DISPLAY_CURSOR)
                .ok()
                .is_some_and(|cookie| cookie.check().is_ok());
        self.cursor_stale = true;
        self.kept = None;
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

    /// Where the pointer's top left corner is in the region, and which
    /// picture of it, if it is on the screen and can be drawn.
    fn pointer_at(&mut self) -> Option<(i32, i32, u32)> {
        let (x, y) = if self.cursor_stale || self.cursor.is_none() {
            let reply = self
                .connection
                .xfixes_get_cursor_image()
                .ok()
                .and_then(|c| c.reply().ok());
            let Some(reply) = reply else {
                self.cursor = None;
                return None;
            };
            let (width, height) = (usize::from(reply.width), usize::from(reply.height));
            if width == 0
                || height == 0
                || width > 256
                || height > 256
                || reply.cursor_image.len() < width * height
            {
                self.cursor = None;
                return None;
            }
            let mut argb = self.cursor.take().map(|c| c.argb).unwrap_or_default();
            argb.clear();
            argb.extend_from_slice(&reply.cursor_image[..width * height]);
            self.cursor = Some(Cursor {
                serial: reply.cursor_serial,
                width,
                height,
                xhot: i32::from(reply.xhot),
                yhot: i32::from(reply.yhot),
                argb,
            });
            self.cursor_stale = !self.cursor_told;
            (i32::from(reply.x), i32::from(reply.y))
        } else {
            let reply = self
                .connection
                .query_pointer(self.root)
                .ok()
                .and_then(|c| c.reply().ok())?;
            if !reply.same_screen {
                return None;
            }
            (i32::from(reply.root_x), i32::from(reply.root_y))
        };
        let cursor = self.cursor.as_ref()?;
        let left = x - cursor.xhot - i32::from(self.region.0);
        let top = y - cursor.yhot - i32::from(self.region.1);
        let (w, h) = (self.width as i32, self.height as i32);
        let seen =
            left < w && top < h && left + cursor.width as i32 > 0 && top + cursor.height as i32 > 0;
        seen.then_some((left, top, cursor.serial))
    }

    /// Puts back what the pointer covered when it was drawn.
    fn undraw_pointer(&mut self) {
        let width = self.width as usize;
        if let Some(part) = self.under.part.take() {
            let row = part.width * 4;
            for (y, from) in self.under.bgra.chunks_exact(row).enumerate() {
                let at = ((part.y + y) * width + part.x) * 4;
                if let Some(into) = self.picture.bgra.get_mut(at..at + row) {
                    into.copy_from_slice(from);
                }
            }
        }
        self.drawn = None;
    }

    /// Draws the pointer into the kept picture with its top left corner at
    /// `left`, `top`, keeping what it covers.
    fn draw_pointer(&mut self, left: i32, top: i32) {
        let Some(cursor) = &self.cursor else { return };
        let (w, h) = (self.width as i32, self.height as i32);
        let (x0, y0) = (left.clamp(0, w), top.clamp(0, h));
        let x1 = (left + cursor.width as i32).clamp(0, w);
        let y1 = (top + cursor.height as i32).clamp(0, h);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let part = Part {
            x: x0 as usize,
            y: y0 as usize,
            width: (x1 - x0) as usize,
            height: (y1 - y0) as usize,
        };
        let width = self.width as usize;
        let under = &mut self.under.bgra;
        under.clear();
        for y in part.y..part.y + part.height {
            let at = (y * width + part.x) * 4;
            let Some(row) = self.picture.bgra.get_mut(at..at + part.width * 4) else {
                // Not drawn further, and what was is put back.
                self.under.part = Some(Part {
                    height: y - part.y,
                    ..part
                });
                self.drawn = Some((left, top, cursor.serial));
                return;
            };
            under.extend_from_slice(row);
            let cy = (y as i32 - top) as usize;
            for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let cx = (part.x as i32 + x as i32 - left) as usize;
                let Some(&argb) = cursor.argb.get(cy * cursor.width + cx) else {
                    continue;
                };
                let a = (argb >> 24) & 0xff;
                if a == 0 {
                    continue;
                }
                // Premultiplied, as XFixes gives it.
                let src = [argb & 0xff, (argb >> 8) & 0xff, (argb >> 16) & 0xff];
                for (dst, s) in pixel.iter_mut().zip(src) {
                    let d = u32::from(*dst);
                    *dst = (s + d * (255 - a) / 255).min(255) as u8;
                }
            }
        }
        self.under.part = Some(part);
        self.drawn = Some((left, top, cursor.serial));
    }

    /// What the server says was drawn in the region since the last look,
    /// with the pointer's changes noted on the way; `None` where it cannot
    /// say (and all of it is to be read).
    fn damaged(&mut self, whole: bool) -> Option<Vec<Part>> {
        let mut drawn = false;
        loop {
            match self.connection.poll_for_event() {
                Ok(Some(Event::DamageNotify(_))) => drawn = true,
                Ok(Some(Event::XfixesCursorNotify(_))) => self.cursor_stale = true,
                // An error of a request without an answer: one of the
                // watch's, as the others are asked with `check`. The server
                // is not trusted to say what was drawn any more.
                Ok(Some(Event::Error(_))) => {
                    self.watch = None;
                    return None;
                }
                Ok(Some(_)) => {}
                Ok(None) => break,
                Err(_) => {
                    self.watch = None;
                    return None;
                }
            }
        }
        let watch = self.watch.as_ref()?;
        if !drawn || whole {
            return Some(Vec::new());
        }
        // What was drawn is moved into `parts`; what is drawn from now on
        // is told again.
        let fetched = self
            .connection
            .damage_subtract(watch.damage, NONE, watch.parts)
            .ok()
            .and_then(|_| self.connection.xfixes_fetch_region(watch.parts).ok())
            .and_then(|cookie| cookie.reply().ok());
        let Some(region) = fetched else {
            self.watch = None;
            return None;
        };
        if region.rectangles.len() > MOST_PARTS {
            return Some(
                Part::within(&region.extents, self.region)
                    .into_iter()
                    .collect(),
            );
        }
        Some(
            region
                .rectangles
                .iter()
                .filter_map(|r| Part::within(r, self.region))
                .collect(),
        )
    }

    /// Looks at the screen again: the picture of it, and whether it
    /// changed since the last look. Where the server says what was drawn,
    /// only that is read, and nothing when nothing was; all of it is read
    /// at the first look, when what is shared moved or changed its size,
    /// and once a second. Alpha is 255.
    pub fn look(&mut self) -> Result<(&Picture, bool), String> {
        self.measure()?;
        if self.watch.is_none() && std::mem::take(&mut self.try_watch) {
            self.watch = Watch::new(&self.connection, self.root);
        }
        let region = self.region;
        let whole = self
            .kept
            .is_none_or(|(kept, at)| kept != region || at.elapsed() >= WHOLE_EVERY);
        let damaged = self.damaged(whole);
        let parts = match damaged {
            Some(parts) if !whole => parts,
            _ => {
                if let Some(watch) = &self.watch {
                    // What was drawn until now is in what is read now.
                    let _ = self.connection.damage_subtract(watch.damage, NONE, NONE);
                }
                vec![Part {
                    x: 0,
                    y: 0,
                    width: self.width as usize,
                    height: self.height as usize,
                }]
            }
        };
        let resized = self.kept.is_none_or(|(kept, _)| kept != region);
        let pointer = if self.pointer {
            self.pointer_at()
        } else {
            None
        };
        if parts.is_empty() && pointer == self.drawn {
            return Ok((&self.picture, false));
        }
        if resized {
            let len = self.width as usize * self.height as usize * 4;
            self.picture.width = self.width;
            self.picture.height = self.height;
            self.picture.bgra.resize(len, 0);
            self.under.part = None;
            self.drawn = None;
        }
        let moved = pointer != self.drawn;
        self.undraw_pointer();
        let mut changed = resized || moved;
        for part in parts {
            changed |= match self.read(part) {
                Ok(changed) => changed,
                Err(why) => {
                    // Half a picture is not kept as if it were the screen.
                    self.kept = None;
                    return Err(why);
                }
            };
        }
        if whole {
            self.kept = Some((region, Instant::now()));
        }
        if let Some((left, top, _)) = pointer {
            self.draw_pointer(left, top);
        }
        Ok((&self.picture, changed))
    }

    /// The screen now, as a picture of its own. Alpha is 255.
    pub fn grab(&mut self) -> Result<Picture, String> {
        self.look().map(|(picture, _)| picture.clone())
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
