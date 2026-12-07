//! X11: CPU frames kept in one buffer and put to the window as an image (`PutImage`), on a
//! connection of this window's own: the server takes the bytes as the frame's, with nothing to
//! convert, for a 24-bit true-colour visual (B, G, R, X in memory) or, when alpha is requested
//! for a transparent window, a 32-bit ARGB true-colour visual (premultiplied B, G, R, A, falling
//! back to 24-bit opaque when the server gave the window no 32-bit visual).
//!
//! The server keeps nothing of a window that isn't on screen yet or was covered (no backing
//! store), and says so with an Expose: this connection asks for the window's, and the frame that
//! finds one sends everything again.
//!
//! Where the server has MIT-SHM 1.2 and the connection passes file descriptors (a local
//! server), the buffer is memory the server maps (`Shm`): a frame is put from it by its place,
//! with no bytes on the socket. Anywhere else (no extension, an older one, a server over TCP,
//! one that refuses the memory, `RUNE_X11_SHM=0`) frames go through the socket as before.

use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::Event;
use x11rb::protocol::shm::{self, ConnectionExt as _};
use x11rb::protocol::xproto::{ChangeWindowAttributesAux, ConnectionExt, CreateGCAux, EventMask, ImageFormat, ImageOrder, VisualClass};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use super::{Canvas, Put, bounds};

/// A `PutImage` request's bytes before its image.
const HEADER: usize = 24;

/// Pixel depth and alpha support matched for an X11 window's visual.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct VisualFormat {
    /// X11 depth passed to `PutImage` (`32` for ARGB TrueColor, `24` for opaque BGRX TrueColor).
    pub(super) depth: u8,
    /// Whether the visual composites per-pixel alpha (`depth == 32`).
    pub(super) has_alpha: bool,
}

/// Pure visual entry for matching without a live X server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct VisualInfo {
    pub(super) id: u32,
    pub(super) depth: u8,
    pub(super) true_color: bool,
    pub(super) rgb_masks: (u32, u32, u32),
}

/// Pure X11 pixmap format entry (`depth`, `bits_per_pixel`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PixmapFormat {
    pub(super) depth: u8,
    pub(super) bits_per_pixel: u8,
}

/// Matches `visual_id` against the X11 server's byte order, pixmap formats, and visual table.
///
/// - When `want_alpha` is `true`: accepts a 32-bit ARGB TrueColor visual (`has_alpha = true`) or
///   falls back to a 24-bit BGRX TrueColor visual (`has_alpha = false`) if the server gave the
///   window no 32-bit visual.
/// - When `want_alpha` is `false`: accepts only a 24-bit BGRX TrueColor visual (unchanged).
pub(super) fn match_visual(
    lsb_first: bool,
    pixmap_formats: &[PixmapFormat],
    visuals: &[VisualInfo],
    visual_id: u32,
    want_alpha: bool,
) -> Option<VisualFormat> {
    if !lsb_first { return None; }
    let visual = visuals.iter().find(|v| {
        v.id == visual_id && v.true_color && v.rgb_masks == (0xff0000, 0xff00, 0xff)
    })?;
    let accepted_depth = match (want_alpha, visual.depth) {
        (true, 32) => 32,
        (_, 24) => 24,
        _ => return None,
    };
    let has_pixmap = pixmap_formats
        .iter()
        .any(|f| f.depth == accepted_depth && f.bits_per_pixel == 32);
    if !has_pixmap { return None; }
    Some(VisualFormat { depth: accepted_depth, has_alpha: accepted_depth == 32 })
}

pub(crate) struct Frames {
    conn: RustConnection,
    window: u32,
    gc: u32,
    depth: u8,
    buffer: Vec<u8>,
    size: (u32, u32),
    /// The buffer holds the frame painted last.
    painted: bool,
    /// The server asked for the window's pixels and hasn't had them since.
    exposed: bool,
    /// The most image bytes one request carries.
    most: usize,
    /// The buffer in memory the server maps, while the server takes it; None to put frames
    /// through the socket.
    shm: Option<Shm>,
    /// Whether to try shared memory for the next buffer (cleared for good when it fails).
    try_shm: bool,
}

/// A buffer the X server maps (MIT-SHM, attached by file descriptor).
struct Shm {
    seg: u32,
    ptr: *mut u8,
    len: usize,
    /// A put from it the server may not have read yet: the buffer isn't written until it has.
    busy: bool,
}

impl Shm {
    /// A `len`-byte buffer the server attaches as segment `seg`, zeroed; None when anything
    /// fails (the memory, the descriptor, or the server's answer).
    fn new(conn: &RustConnection, len: usize) -> Option<Shm> {
        use std::os::fd::{FromRawFd, OwnedFd};
        let seg = conn.generate_id().ok()?;
        // SAFETY: a name and flags memfd_create takes; the descriptor it returns is owned here.
        let fd = unsafe { libc::memfd_create(c"rune-frame".as_ptr(), libc::MFD_CLOEXEC) };
        if fd < 0 { return None; }
        // SAFETY: `fd` was just made and nothing else owns it.
        let fd = unsafe { OwnedFd::from_raw_fd(fd) };
        use std::os::fd::AsRawFd;
        // SAFETY: a descriptor of ours, sized before it is mapped.
        if unsafe { libc::ftruncate(fd.as_raw_fd(), len as libc::off_t) } != 0 { return None; }
        // SAFETY: maps `len` bytes of the file just sized, shared, readable and writable.
        let ptr = unsafe { libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, fd.as_raw_fd(), 0) };
        if ptr == libc::MAP_FAILED { return None; }
        let shm = Shm { seg, ptr: ptr.cast(), len, busy: false };
        // The descriptor goes to the server, which maps it too; a connection that can't pass one
        // (TCP) fails here, and a server that can't map it says so in the check.
        let attached = conn.shm_attach_fd(seg, fd, true).ok().map(|c| c.check().is_ok()).unwrap_or(false);
        if !attached {
            // SAFETY: the mapping made above, unmapped once: `shm` is forgotten, not dropped.
            unsafe { libc::munmap(shm.ptr.cast(), shm.len) };
            std::mem::forget(shm);
            return None;
        }
        Some(shm)
    }

    fn bytes(&mut self) -> &mut [u8] {
        // SAFETY: `len` bytes mapped for as long as `self` lives, written only here while the
        // server isn't reading them (`busy`).
        unsafe { std::slice::from_raw_parts_mut(self.ptr, self.len) }
    }

    fn view(&self) -> &[u8] {
        // SAFETY: as `bytes`; the server only reads them too.
        unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
    }

    fn drop_with(self, conn: &RustConnection) {
        conn.shm_detach(self.seg).ok();
        // SAFETY: the mapping `new` made; the server has its own and is told to let go first.
        unsafe { libc::munmap(self.ptr.cast(), self.len) };
    }
}

/// Whether the server has MIT-SHM with descriptors (1.2 or later).
fn has_shm(conn: &RustConnection) -> bool {
    if std::env::var_os("RUNE_X11_SHM").is_some_and(|v| v == "0") { return false; }
    if !matches!(conn.extension_information(shm::X11_EXTENSION_NAME), Ok(Some(_))) { return false; }
    conn.shm_query_version().ok().and_then(|c| c.reply().ok()).is_some_and(|v| (v.major_version, v.minor_version) >= (1, 2))
}

impl Frames {
    pub(super) fn new(window: u32, visual: u32, alpha: bool) -> Option<Frames> {
        let (conn, _) = x11rb::connect(None).ok()?;
        let setup = conn.setup();
        let formats: Vec<PixmapFormat> = setup
            .pixmap_formats
            .iter()
            .map(|f| PixmapFormat { depth: f.depth, bits_per_pixel: f.bits_per_pixel })
            .collect();
        let visuals: Vec<VisualInfo> = setup
            .roots
            .iter()
            .flat_map(|root| &root.allowed_depths)
            .flat_map(|d| {
                d.visuals.iter().map(move |v| VisualInfo {
                    id: v.visual_id,
                    depth: d.depth,
                    true_color: v.class == VisualClass::TRUE_COLOR,
                    rgb_masks: (v.red_mask, v.green_mask, v.blue_mask),
                })
            })
            .collect();
        let matched = match_visual(
            setup.image_byte_order == ImageOrder::LSB_FIRST,
            &formats,
            &visuals,
            visual,
            alpha,
        )?;
        let gc = conn.generate_id().ok()?;
        conn.create_gc(gc, window, &CreateGCAux::new().graphics_exposures(0)).ok()?;
        conn.change_window_attributes(window, &ChangeWindowAttributesAux::new().event_mask(EventMask::EXPOSURE)).ok()?;
        // Asks the server once how long a request may be.
        let most = conn.maximum_request_bytes().saturating_sub(HEADER);
        let try_shm = has_shm(&conn);
        Some(Frames { conn, window, gc, depth: matched.depth, buffer: Vec::new(), size: (0, 0), painted: false, exposed: false, most, shm: None, try_shm })
    }

    /// Whether frames go through shared memory now.
    #[cfg(test)]
    pub(super) fn shared(&self) -> bool { self.shm.is_some() }

    /// Reads what the server sent, noting Exposes and that it read a frame from shared memory.
    fn take_events(&mut self) {
        while let Ok(Some(event)) = self.conn.poll_for_event() {
            match event {
                Event::Expose(_) => self.exposed = true,
                Event::ShmCompletion(_) => if let Some(s) = &mut self.shm { s.busy = false },
                _ => {}
            }
        }
    }

    pub(super) fn has_alpha(&self) -> bool { self.depth == 32 }

    pub(super) fn begin(&mut self, size: (u32, u32)) -> Option<Canvas<'_>> {
        let size = (size.0.clamp(1, u32::from(u16::MAX)), size.1.clamp(1, u32::from(u16::MAX)));
        let len = size.0 as usize * size.1 as usize * 4;
        if self.size != size {
            if let Some(old) = self.shm.take() { old.drop_with(&self.conn); }
            if self.try_shm {
                self.shm = Shm::new(&self.conn, len);
                self.try_shm = self.shm.is_some();
            }
            self.buffer = if self.shm.is_some() { Vec::new() } else { vec![0; len] };
            self.size = size;
            self.painted = false;
        }
        if let Some(shm) = &self.shm && shm.busy {
            // The server reads a put whole before it answers anything sent after it: a round trip
            // and the buffer is ours again, whether or not its completion has arrived yet.
            self.take_events();
            if self.shm.as_ref().is_some_and(|s| s.busy) {
                self.conn.sync().ok();
                self.take_events();
                if let Some(s) = &mut self.shm { s.busy = false; }
            }
        }
        let bytes = match &mut self.shm { Some(s) => s.bytes(), None => &mut self.buffer[..] };
        Some(Canvas { bytes, stride: size.0 as usize * 4, kept: self.painted })
    }

    pub(super) fn present(&mut self, put: Put<'_>) -> bool {
        self.painted = true;
        let all = [0, 0, self.size.0, self.size.1];
        // One image for all that changed: the server may show the window between two.
        let Some([x0, y0, x1, y1]) = (match put { Put::Rects(rects) => bounds(rects, self.size), Put::All => Some(all) }) else { return false };
        if let Some(shm) = &mut self.shm {
            let (w, h) = (self.size.0 as u16, self.size.1 as u16);
            let sent = self.conn.shm_put_image(self.window, self.gc, w, h, x0 as u16, y0 as u16, (x1 - x0) as u16, (y1 - y0) as u16, x0 as i16, y0 as i16, self.depth, ImageFormat::Z_PIXMAP.into(), true, shm.seg, 0).is_ok();
            shm.busy = sent;
            if !sent { return false; }
            if matches!(put, Put::All) { self.exposed = false; }
            return self.conn.flush().is_ok();
        }
        let (stride, row) = (self.size.0 as usize * 4, (x1 - x0) as usize * 4);
        if row > self.most { return false; }
        let whole_rows = x0 == 0 && x1 == self.size.0;
        let mut strip = Vec::new();
        let mut y = y0;
        while y < y1 {
            let rows = ((self.most / row) as u32).min(y1 - y);
            let image = if whole_rows {
                &self.buffer[y as usize * stride..(y + rows) as usize * stride]
            } else {
                strip.clear();
                for line in y..y + rows {
                    let at = line as usize * stride + x0 as usize * 4;
                    strip.extend_from_slice(&self.buffer[at..at + row]);
                }
                &strip[..]
            };
            if self.conn.put_image(ImageFormat::Z_PIXMAP, self.window, self.gc, (x1 - x0) as u16, rows as u16, x0 as i16, y as i16, 0, self.depth, image).is_err() { return false; }
            y += rows;
        }
        if matches!(put, Put::All) { self.exposed = false; }
        self.conn.flush().is_ok()
    }

    pub(super) fn exposed(&mut self, wait: bool) -> bool {
        if wait { self.conn.sync().ok(); }
        self.take_events();
        self.exposed
    }

    pub(super) fn forget(&mut self) { self.painted = false; }

    pub(super) fn last(&self) -> Option<(Vec<u8>, (u32, u32))> {
        if !self.painted { return None; }
        let bytes = match &self.shm { Some(s) => s.view().to_vec(), None => self.buffer.clone() };
        Some((bytes, self.size))
    }
}

impl Drop for Frames {
    fn drop(&mut self) {
        if let Some(shm) = self.shm.take() { shm.drop_with(&self.conn); }
        self.conn.free_gc(self.gc).ok();
        self.conn.flush().ok();
    }
}

/// On the display `DISPLAY` names (skipped without one): frames put to a window read back the
/// same, through shared memory where `RUNE_TRIAL_EXPECT_SHM=1` says the server takes it and
/// through the socket where it says 0 (`native/rune-trial-tests.sh` runs it on servers of both).
#[cfg(test)]
mod display_tests {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{ConnectionExt, CreateWindowAux, EventMask, ImageFormat, WindowClass};
    use x11rb::wrapper::ConnectionExt as _;

    use super::{Frames, Put};

    #[test]
    fn frames_reach_the_window_through_shared_memory_or_the_socket() {
        let Ok((conn, screen)) = x11rb::connect(None) else { eprintln!("no display: skipped"); return };
        let root = &conn.setup().roots[screen];
        let (root_window, visual, depth) = (root.root, root.root_visual, root.root_depth);
        if depth != 24 { eprintln!("not a 24-bit screen: skipped"); return; }
        let window = conn.generate_id().expect("an id");
        conn.create_window(depth, window, root_window, 0, 0, 320, 240, 0, WindowClass::INPUT_OUTPUT, visual, &CreateWindowAux::new().event_mask(EventMask::EXPOSURE)).expect("a window");
        conn.map_window(window).expect("mapped");
        conn.sync().expect("synced");
        let mut frames = Frames::new(window, visual, false).expect("frames for a 24-bit window");
        let expect = std::env::var("RUNE_TRIAL_EXPECT_SHM").ok();
        for (n, size) in [(320u32, 240u32), (320, 240), (320, 240), (200, 120), (200, 120)].into_iter().enumerate() {
            let canvas = frames.begin(size).expect("a buffer");
            assert_eq!(canvas.kept, n != 0 && n != 3, "frame {n}: the buffer keeps the last frame unless it was made anew");
            let stride = canvas.stride;
            for y in 0..size.1 as usize {
                for x in 0..size.0 as usize {
                    let at = y * stride + x * 4;
                    canvas.bytes[at..at + 4].copy_from_slice(&[(x * 3 + n * 40) as u8, (y * 5) as u8, (x ^ y) as u8 ^ n as u8, 255]);
                }
            }
            // The first frame of each size whole, then a part of it.
            let part = [[13, 21, 150, 97]];
            let put = if n == 0 || n == 3 { Put::All } else { Put::Rects(&part) };
            assert!(frames.present(put), "frame {n} sent");
            if let Some(e) = &expect { assert_eq!(frames.shared(), e == "1", "frame {n}: shared memory"); }
            // Its connection's round trip: the server has drawn the put before reading back on ours.
            frames.exposed(true);
            let (x0, y0, x1, y1) = match put { Put::All => (0, 0, size.0, size.1), Put::Rects(r) => (r[0][0], r[0][1], r[0][2], r[0][3]) };
            let image = conn.get_image(ImageFormat::Z_PIXMAP, window, 0, 0, size.0 as u16, size.1 as u16, !0).expect("asked").reply().expect("read back");
            for y in y0..y1 {
                for x in x0..x1 {
                    let at = (y * size.0 + x) as usize * 4;
                    let want = [((x * 3) as usize + n * 40) as u8, (y * 5) as u8, (x ^ y) as u8 ^ n as u8];
                    assert_eq!(image.data[at..at + 3], want, "frame {n}: pixel ({x}, {y})");
                }
            }
        }
        eprintln!("frames went through {}", if frames.shared() { "shared memory" } else { "the socket" });
        drop(frames);
        conn.destroy_window(window).ok();
        conn.flush().ok();
    }
}
