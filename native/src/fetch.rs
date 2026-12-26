//! What travels beside the WebSocket, over plain HTTP: pictures of members
//! and servers, thumbnails and files, sounds, and uploads.
//!
//! The server is held here to what the author signed: a file named in a
//! message by its SHA-256 is checked against it before it is shown or
//! kept. Pictures are decoded on a thread of their own, no larger than
//! 8192 pixels a side and no more than 256 MB each while decoding (with
//! [`AT_ONCE`] at once, their bodies included, about 1.3 GB at worst),
//! and made no larger than they are drawn. At most [`AT_ONCE`] requests
//! run at a time and [`QUEUED`] wait, and of these one server has at most
//! [`SERVER_AT_ONCE`] and [`SERVER_QUEUED`]: one that is slow holds up
//! only its own. What finds its queue full is not fetched now.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::time::Duration;

use rune::Pixels;
use schatter_core::http::{self, Limits};
use sha2::{Digest, Sha256};

/// Requests running at once.
pub const AT_ONCE: usize = 4;
/// Requests waiting, at most.
pub const QUEUED: usize = 256;
/// Of these, one server's at most.
pub const SERVER_AT_ONCE: usize = 2;
pub const SERVER_QUEUED: usize = 64;
/// A request a server answers with "too many" (429) is asked again after
/// [`SLOWED_FOR`], so many times at most: a server's budget for downloads
/// (`server/src/budget.rs`) lets a few hundred go at once, then twenty a
/// second.
const SLOWED: u32 = 8;
const SLOWED_FOR: Duration = Duration::from_secs(1);
/// Servers whose share is kept: as many as the rail holds, and the
/// shares of those with nothing under way are let go of beyond that.
const SERVERS: usize = crate::store::MAX_LIST;

/// A picture to fetch, which is also what it is known by.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Wanted {
    /// A member's picture or a server's icon (`/api/avatar/{hash}`).
    Avatar { server: String, hash: String },
    /// The picture a member chose for the top of their card, from the
    /// same place: wide, so kept larger than a face.
    Card { server: String, hash: String },
    /// The thumbnail of a file in a message: its hash is signed.
    Thumb { server: String, hash: String },
    /// A picture in a message, whole, for looking at.
    Original {
        server: String,
        hash: String,
        name: String,
    },
    /// A picture of an ephemeral message: decoded from the bytes that
    /// came, which the window holds, and never fetched. `whole` for the
    /// viewer, else as small as it is drawn in the chat.
    Eph {
        server: String,
        id: String,
        author: String,
        file: usize,
        whole: bool,
    },
}

impl Wanted {
    pub fn server(&self) -> &str {
        match self {
            Wanted::Avatar { server, .. }
            | Wanted::Card { server, .. }
            | Wanted::Thumb { server, .. }
            | Wanted::Original { server, .. }
            | Wanted::Eph { server, .. } => server,
        }
    }

    /// The box it is made to fit, in pixels: the largest it is drawn at.
    /// More would only fill the memory and the graphics card. A thumbnail
    /// is drawn in a box of at most 400 × 300 points, so it is made for
    /// the window's density as it is now ([`density`]); faces and cards
    /// for a screen of twice the density.
    fn fit(&self) -> (u32, u32) {
        match self {
            Wanted::Avatar { .. } => (160, 160),
            // A card is 300 wide.
            Wanted::Card { .. } => (640, 640),
            Wanted::Thumb { .. } | Wanted::Eph { whole: false, .. } => thumb_fit(density()),
            Wanted::Original { .. } | Wanted::Eph { whole: true, .. } => (4096, 4096),
        }
    }

    /// Whether it is made for the window's density (see [`Wanted::fit`]):
    /// made again when that grows.
    pub fn follows_density(&self) -> bool {
        matches!(
            self,
            Wanted::Thumb { .. } | Wanted::Eph { whole: false, .. }
        )
    }

    /// Whether a GIF of this kind moves: those shown in the viewer and
    /// those of ephemeral messages. Thumbnails, faces and cards stand
    /// still.
    fn moves(&self) -> bool {
        matches!(self, Wanted::Original { .. } | Wanted::Eph { .. })
    }

    /// Whether it is a whole picture, for the viewer: the first to go
    /// when the pictures kept take too much room.
    pub fn whole(&self) -> bool {
        matches!(
            self,
            Wanted::Original { .. } | Wanted::Eph { whole: true, .. }
        )
    }

    fn max_bytes(&self) -> usize {
        match self {
            Wanted::Avatar { .. } | Wanted::Card { .. } => 2 << 20,
            Wanted::Thumb { .. } => 4 << 20,
            Wanted::Original { .. } => 64 << 20,
            // Held already, and no larger than an ephemeral message's files.
            Wanted::Eph { .. } => {
                usize::try_from(schatter_core::ephemeral::MAX_BYTES).unwrap_or(usize::MAX)
            }
        }
    }

    /// Whether the bytes must have this hash: those named in a signed
    /// message must. An avatar's hash is the server's name for it.
    fn signed(&self) -> Option<&str> {
        match self {
            // An ephemeral file was checked against its sender's hash as
            // it arrived, and is never fetched.
            Wanted::Avatar { .. } | Wanted::Card { .. } | Wanted::Eph { .. } => None,
            Wanted::Thumb { hash, .. } | Wanted::Original { hash, .. } => Some(hash),
        }
    }

    fn path(&self, file_key: &str) -> Option<String> {
        let hex = |h: &str| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit());
        match self {
            Wanted::Avatar { hash, .. } | Wanted::Card { hash, .. } if hex(hash) => {
                Some(format!("/api/avatar/{hash}"))
            }
            Wanted::Thumb { hash, .. } if hex(hash) && !file_key.is_empty() => {
                Some(format!("/f/{hash}/thumb?k={}", http::encode(file_key)))
            }
            Wanted::Original { hash, name, .. } if hex(hash) && !file_key.is_empty() => {
                Some(format!(
                    "/f/{hash}/{}?k={}",
                    http::encode(&cut_name(name)),
                    http::encode(file_key)
                ))
            }
            _ => None,
        }
    }
}

/// Device pixels to a point of the window (its scale times the zoom the
/// person chose), in hundredths: what thumbnails are made for. Twice the
/// density until the window says.
static DENSITY: AtomicU32 = AtomicU32::new(200);

/// The density thumbnails are made for, held to 1 to 4: a scale a desktop
/// gives that is not one is not taken.
pub fn density() -> f32 {
    DENSITY.load(Ordering::Relaxed) as f32 / 100.0
}

/// The window draws at `scale` device pixels to a point now. Says whether
/// that is more than thumbnails were made for until now: those are then
/// to be made again, or they would be drawn blurred.
pub fn set_density(scale: f32) -> bool {
    let scale = if scale.is_finite() { scale } else { 1.0 };
    let hundredths = (scale.clamp(1.0, 4.0) * 100.0).round() as u32;
    DENSITY.swap(hundredths, Ordering::Relaxed) < hundredths
}

/// The box a thumbnail is made to fit at `density`: 400 × 300 points.
pub fn thumb_fit(density: f32) -> (u32, u32) {
    let d = if density.is_finite() {
        density.clamp(1.0, 4.0)
    } else {
        1.0
    };
    ((400.0 * d).ceil() as u32, (300.0 * d).ceil() as u32)
}

/// The frames of an animated GIF that are kept, and no more than this:
/// 200 of them, 96 MB all together, none larger than 2048 pixels a side
/// before it is made the size it is drawn at (at most 1024). What has
/// more than that is cut where it stops fitting and goes round from there.
pub const ANIM_FRAMES: usize = 200;
pub const ANIM_BYTES: usize = 96 << 20;
pub const ANIM_CANVAS: u32 = 2048;
pub const ANIM_SIDE: u32 = 1024;

/// The pictures of an animation, one after the other, each with how long it
/// stays (milliseconds).
pub struct Frames {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<Vec<u8>>,
    pub delays: Vec<u32>,
}

impl Frames {
    /// What the frames take.
    pub fn bytes(&self) -> u64 {
        self.rgba.iter().map(|f| f.len() as u64).sum()
    }
}

/// A picture ready to draw.
#[derive(Clone)]
pub struct Picture {
    pub pixels: Pixels,
    /// The frames of a GIF that moves; `pixels` shows the first until the
    /// window sets the next.
    pub frames: Option<Arc<Frames>>,
    pub width: u32,
    pub height: u32,
    /// The size it has in its file, before it was made smaller to be
    /// drawn: the viewer says how large it is shown by this.
    pub source: (u32, u32),
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Picture({}×{})", self.width, self.height)
    }
}

/// Whether `c` turns the text after it around, or breaks the line: the
/// characters the server refuses in a file's name and a poke's line
/// (U+202A to U+202E, U+2066 to U+2069, U+2028, U+2029), and the core in
/// an ephemeral file's. With one of them `photo<U+202E>gpj.exe` reads
/// `photoexe.jpg` and is saved as a program.
pub fn turns(c: char) -> bool {
    matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{2028}' | '\u{2029}')
}

fn cut_name(name: &str) -> String {
    let name: String = name
        .chars()
        .filter(|c| !c.is_control() && !turns(*c))
        .take(200)
        .collect();
    if name.is_empty() { "file".into() } else { name }
}

pub fn sha256_hex(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Fetches pictures, a few at a time.
#[derive(Clone)]
pub struct Fetcher {
    gate: Arc<tokio::sync::Semaphore>,
    waiting: Arc<AtomicUsize>,
    /// Each server's share: its own gate, and how many of its requests
    /// are under way or waiting.
    servers: Arc<std::sync::Mutex<std::collections::HashMap<String, Share>>>,
}

#[derive(Clone)]
struct Share {
    gate: Arc<tokio::sync::Semaphore>,
    waiting: Arc<AtomicUsize>,
}

impl Default for Fetcher {
    fn default() -> Self {
        Self {
            gate: Arc::new(tokio::sync::Semaphore::new(AT_ONCE)),
            waiting: Arc::new(AtomicUsize::new(0)),
            servers: Default::default(),
        }
    }
}

impl Fetcher {
    /// Fetches `wanted` from the server at `address` and calls `done` with
    /// the picture, or with `None` when there is none to be had. Must be
    /// called within the runtime. `false`: the queue is full, nothing was
    /// started.
    pub fn picture(
        &self,
        address: String,
        file_key: String,
        wanted: Wanted,
        done: impl FnOnce(Wanted, Option<Picture>) + Send + 'static,
    ) -> bool {
        let Some(share) = self.share(&address) else {
            return false;
        };
        if share.waiting.fetch_add(1, Ordering::Relaxed) >= SERVER_QUEUED {
            share.waiting.fetch_sub(1, Ordering::Relaxed);
            return false;
        }
        if self.waiting.fetch_add(1, Ordering::Relaxed) >= QUEUED {
            self.waiting.fetch_sub(1, Ordering::Relaxed);
            share.waiting.fetch_sub(1, Ordering::Relaxed);
            return false;
        }
        let gate = self.gate.clone();
        let waiting = self.waiting.clone();
        tokio::spawn(async move {
            let picture = async {
                // The server's own turn first: while one server's requests
                // wait for it, they hold none of the turns of the others.
                let its_turn = share.gate.acquire().await.ok()?;
                let path = wanted.path(&file_key)?;
                let limits = Limits::new(wanted.max_bytes(), Duration::from_secs(60));
                let mut slowed = 0;
                let (response, _turn) = loop {
                    let turn = gate.acquire().await.ok()?;
                    let response = http::get(&address, &path, &limits).await.ok()?;
                    // Too many: what the server lets this member download
                    // is spent for now, and it says to come back in a
                    // second. This server's requests wait that long, the
                    // others' do not; a picture is not "not read" for it.
                    if response.status == 429 && slowed < SLOWED {
                        slowed += 1;
                        drop(turn);
                        tokio::time::sleep(SLOWED_FOR).await;
                        continue;
                    }
                    break (response, turn);
                };
                if !response.ok() {
                    return None;
                }
                if let Some(hash) = wanted.signed()
                    && sha256_hex(&response.body) != hash.to_ascii_lowercase()
                {
                    log::warn!("a file did not have the hash its message gave");
                    return None;
                }
                // The server's turn is for talking to it: the next of its
                // requests goes while this one is decoded. The decoding
                // keeps the turn of all, which bounds what is decoded at
                // once.
                drop(its_turn);
                let (fit, moves) = (wanted.fit(), wanted.moves());
                tokio::task::spawn_blocking(move || decode_for(&response.body, fit, moves))
                    .await
                    .ok()
                    .flatten()
            }
            .await;
            waiting.fetch_sub(1, Ordering::Relaxed);
            share.waiting.fetch_sub(1, Ordering::Relaxed);
            done(wanted, picture);
        });
        true
    }

    /// Decodes a picture whose bytes are here already (an ephemeral
    /// message's), in the same turns as those fetched: at most
    /// [`AT_ONCE`] at a time with them, and [`QUEUED`] waiting. `false`:
    /// the queue is full, nothing was started.
    pub fn local(
        &self,
        wanted: Wanted,
        bytes: Arc<Vec<u8>>,
        done: impl FnOnce(Wanted, Option<Picture>) + Send + 'static,
    ) -> bool {
        if self.waiting.fetch_add(1, Ordering::Relaxed) >= QUEUED {
            self.waiting.fetch_sub(1, Ordering::Relaxed);
            return false;
        }
        let gate = self.gate.clone();
        let waiting = self.waiting.clone();
        tokio::spawn(async move {
            let picture = async {
                let _turn = gate.acquire().await.ok()?;
                let (fit, moves) = (wanted.fit(), wanted.moves());
                tokio::task::spawn_blocking(move || decode_for(&bytes, fit, moves))
                    .await
                    .ok()
                    .flatten()
            }
            .await;
            waiting.fetch_sub(1, Ordering::Relaxed);
            done(wanted, picture);
        });
        true
    }

    /// The share of the server at `address`; `None` when as many servers
    /// as are kept have requests under way.
    fn share(&self, address: &str) -> Option<Share> {
        let mut servers = self.servers.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(share) = servers.get(address) {
            return Some(share.clone());
        }
        if servers.len() >= SERVERS {
            servers.retain(|_, s| s.waiting.load(Ordering::Relaxed) > 0);
            if servers.len() >= SERVERS {
                return None;
            }
        }
        let share = Share {
            gate: Arc::new(tokio::sync::Semaphore::new(SERVER_AT_ONCE)),
            waiting: Arc::new(AtomicUsize::new(0)),
        };
        servers.insert(address.to_owned(), share.clone());
        Some(share)
    }
}

/// Which kind of picture `bytes` begin as, of the four that are shown:
/// PNG, JPEG, GIF and WebP, as the web client shows them. The `image`
/// crate is built with more decoders than these (Rune asks for BMP and
/// ICO, and cargo gives a crate every feature anyone asked of it), and
/// guessing would hand a server's bytes to whichever of them fits. Only
/// these four are ever given bytes that were sent here.
fn picture_format(bytes: &[u8]) -> Option<image::ImageFormat> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(image::ImageFormat::Png)
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some(image::ImageFormat::Jpeg)
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some(image::ImageFormat::Gif)
    } else if bytes.get(..4) == Some(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some(image::ImageFormat::WebP)
    } else {
        None
    }
}

/// Whether `bytes` begin as a picture of a kind that is shown.
pub fn is_picture(bytes: &[u8]) -> bool {
    picture_format(bytes).is_some()
}

/// Something to decode `bytes` with, if they are a picture of a kind that
/// is shown.
fn picture_reader(bytes: &[u8]) -> Option<image::ImageReader<std::io::Cursor<&[u8]>>> {
    let format = picture_format(bytes)?;
    Some(image::ImageReader::with_format(
        std::io::Cursor::new(bytes),
        format,
    ))
}

/// A picture made of a file's bytes, no larger than `side` a side; `None`
/// for what is no picture, or one too large to decode.
#[cfg(test)]
pub fn decode(bytes: &[u8], side: u32) -> Option<Picture> {
    decode_for(bytes, (side, side), false)
}

/// [`decode`], made to fit a box of `fit` pixels; a GIF that has more
/// than one picture, where `moves`, comes with them (see [`ANIM_FRAMES`]).
pub fn decode_for(bytes: &[u8], fit: (u32, u32), moves: bool) -> Option<Picture> {
    let mut still = decode_still(bytes, fit)?;
    if moves
        && picture_format(bytes) == Some(image::ImageFormat::Gif)
        && let Some(frames) = animation(bytes, (fit.0.min(ANIM_SIDE), fit.1.min(ANIM_SIDE)))
    {
        // The first picture of it is what stands until the next is set.
        still
            .pixels
            .set(frames.width, frames.height, frames.rgba[0].clone());
        (still.width, still.height) = (frames.width, frames.height);
        still.frames = Some(Arc::new(frames));
    }
    Some(still)
}

/// The frames of a GIF made to fit `fit`, if it moves and its
/// canvas is no larger than [`ANIM_CANVAS`]: as many as fit in
/// [`ANIM_FRAMES`] and [`ANIM_BYTES`]. A frame that does not decode ends it
/// there.
fn animation(bytes: &[u8], fit: (u32, u32)) -> Option<Frames> {
    use image::{AnimationDecoder, ImageDecoder};
    let mut decoder = image::codecs::gif::GifDecoder::new(std::io::Cursor::new(bytes)).ok()?;
    // The decoder starts without bounds, and each frame of a GIF names its
    // own size, which it is allocated at before it is laid on the canvas:
    // a frame larger than the canvas may be is refused, as a picture is.
    decoder.set_limits(limits(ANIM_CANVAS)).ok()?;
    let (width, height) = decoder.dimensions();
    if width == 0 || height == 0 || width > ANIM_CANVAS || height > ANIM_CANVAS {
        return None;
    }
    let scale = (f64::from(fit.0) / f64::from(width))
        .min(f64::from(fit.1) / f64::from(height))
        .min(1.0);
    let w = ((f64::from(width) * scale).round() as u32).max(1);
    let h = ((f64::from(height) * scale).round() as u32).max(1);
    let each = w as usize * h as usize * 4;
    let mut rgba: Vec<Vec<u8>> = Vec::new();
    let mut delays = Vec::new();
    let mut total = 0usize;
    for frame in decoder.into_frames().take(ANIM_FRAMES) {
        let Ok(frame) = frame else { break };
        if total.saturating_add(each) > ANIM_BYTES {
            break;
        }
        let (numer, denom) = frame.delay().numer_denom_ms();
        let ms = numer / denom.max(1);
        let buffer = frame.into_buffer();
        let buffer = if (w, h) == buffer.dimensions() {
            buffer
        } else {
            image::imageops::thumbnail(&buffer, w, h)
        };
        total += each;
        // As a browser keeps time: a frame asked for less than 20 ms is
        // kept for 100.
        delays.push(if ms < 20 { 100 } else { ms.min(60_000) });
        rgba.push(buffer.into_raw());
    }
    (rgba.len() > 1).then_some(Frames {
        width: w,
        height: h,
        rgba,
        delays,
    })
}

/// A picture of one's own, chosen to be sent (the one behind one's card),
/// decoded within the same bounds as what a server sends: PNG, JPEG or GIF
/// by its first bytes, 8192 pixels a side, 256 MB while decoding. The
/// format comes with it; `None` for anything else.
pub fn decode_chosen(bytes: &[u8]) -> Option<(image::ImageFormat, image::DynamicImage)> {
    let format = picture_format(bytes).filter(|f| *f != image::ImageFormat::WebP)?;
    Some((format, bounded(picture_reader(bytes)?).decode().ok()?))
}

/// The bounds every picture is decoded within.
fn bounded(
    mut reader: image::ImageReader<std::io::Cursor<&[u8]>>,
) -> image::ImageReader<std::io::Cursor<&[u8]>> {
    reader.limits(limits(8192));
    reader
}

/// At most `side` pixels a side, and 256 MB while decoding.
fn limits(side: u32) -> image::Limits {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(side);
    limits.max_image_height = Some(side);
    limits.max_alloc = Some(256 << 20);
    limits
}

fn decode_still(bytes: &[u8], fit: (u32, u32)) -> Option<Picture> {
    let image = bounded(picture_reader(bytes)?).decode().ok()?;
    let source = (image.width(), image.height());
    let image = if image.width() > fit.0 || image.height() > fit.1 {
        image.thumbnail(fit.0.max(1), fit.1.max(1))
    } else {
        image
    };
    let rgba = image.into_rgba8();
    let (width, height) = rgba.dimensions();
    if width == 0 || height == 0 {
        return None;
    }
    let pixels = Pixels::new();
    pixels.set(width, height, rgba.into_raw());
    Some(Picture {
        pixels,
        frames: None,
        width,
        height,
        source,
    })
}

// ------------------------------------------------------------ uploads

/// A file to send, as the window hands it over.
#[derive(Debug, Clone)]
pub struct Upload {
    /// The window's number for it.
    pub local: u64,
    pub server: String,
    pub channel: String,
    pub path: PathBuf,
    /// Take where a photo was taken out of it before it is sent.
    pub strip_location: bool,
}

/// What the window is told of an upload.
#[derive(Debug, Clone, PartialEq)]
pub enum Progress {
    /// Read and hashed; this much of how much is sent.
    Sending {
        sent: u64,
        total: u64,
    },
    /// On the server: what goes into the message's `meta`.
    Done(MetaFile),
    Failed(String),
}

/// A file as a message names it (`meta.files`): its hash, name, size,
/// type, picture size and thumbnail. Signed with the message.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MetaFile {
    pub h: String,
    pub n: String,
    pub s: u64,
    pub m: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub w: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ht: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub t: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sp: bool,
}

/// A file read and made ready to send: the bytes as they go out, and the
/// thumbnail of a picture.
///
/// The bytes are shared with the task that sends them, never copied for it.
pub struct Prepared {
    pub data: Arc<Vec<u8>>,
    pub name: String,
    pub mime: String,
    pub size: (Option<u32>, Option<u32>),
    pub thumb: Option<Arc<Vec<u8>>>,
}

/// The longest side of a thumbnail, and its largest size.
const THUMB_SIDE: u32 = 480;
const THUMB_BYTES: usize = 64 * 1024;

/// Reads a file of at most `max` bytes and makes it ready to send.
pub fn prepare(path: &std::path::Path, max: u64, strip: bool) -> Result<Prepared, String> {
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if meta.len() == 0 {
        return Err("empty".into());
    }
    if meta.len() > max {
        return Err("too large".into());
    }
    let mut data = std::fs::read(path).map_err(|e| e.to_string())?;
    let name = safe_name(
        &path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
    );
    let mime = mime_of(&data, &name);
    if strip {
        data = strip_location(&data, &mime);
    }
    let mut size = (None, None);
    let mut thumb = None;
    if mime.starts_with("image/")
        && let Some(mut reader) = picture_reader(&data)
    {
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(16384);
        limits.max_image_height = Some(16384);
        limits.max_alloc = Some(512 << 20);
        reader.limits(limits);
        if let Ok(image) = reader.decode() {
            size = (Some(image.width()), Some(image.height()));
            thumb = thumbnail(&image);
        }
    }
    Ok(Prepared {
        data: Arc::new(data),
        name,
        mime,
        size,
        thumb: thumb.map(Arc::new),
    })
}

/// A JPEG of at most [`THUMB_SIDE`] a side and [`THUMB_BYTES`] bytes.
fn thumbnail(image: &image::DynamicImage) -> Option<Vec<u8>> {
    let small = image.thumbnail(THUMB_SIDE, THUMB_SIDE).into_rgb8();
    for quality in [85u8, 70, 50, 30] {
        let mut out = Vec::new();
        let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality);
        if encoder.encode_image(&small).is_ok() && out.len() <= THUMB_BYTES {
            return Some(out);
        }
    }
    None
}

/// A name a server takes for a file, and the name a file a server names
/// is shown and saved under: no path, no control characters, nothing that
/// turns the text around ([`turns`]), at most 200 characters. What is
/// shown is what is written, so the name read is the name on the disk.
pub fn safe_name(name: &str) -> String {
    let name: String = name
        .chars()
        .map(|c| {
            if c.is_control() || turns(c) || matches!(c, '/' | '\\') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let name = name.trim().trim_start_matches('.');
    let mut out: String = name.chars().take(200).collect();
    if out.is_empty() {
        out = "file".into();
    }
    out
}

/// The person's own folder: `%USERPROFILE%` on Windows, which has no
/// `HOME`; `$HOME` elsewhere.
pub fn home() -> Option<PathBuf> {
    home_from(cfg!(windows), |name| std::env::var_os(name))
}

fn home_from(windows: bool, var: impl Fn(&str) -> Option<std::ffi::OsString>) -> Option<PathBuf> {
    let name = if windows { "USERPROFILE" } else { "HOME" };
    var(name).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// Where a file the person saves is offered to go: their Downloads
/// folder, else their own folder, else the temporary one. On Windows the
/// Downloads folder is the one the shell knows, wherever it was moved.
pub fn downloads() -> PathBuf {
    let known = known_downloads().or_else(|| home().map(|h| h.join("Downloads")));
    downloads_from(known, home(), |d| d.is_dir())
}

fn downloads_from(
    downloads: Option<PathBuf>,
    home: Option<PathBuf>,
    is_dir: impl Fn(&Path) -> bool,
) -> PathBuf {
    downloads
        .filter(|d| is_dir(d))
        .or(home.filter(|h| is_dir(h)))
        .unwrap_or_else(std::env::temp_dir)
}

#[cfg(windows)]
fn known_downloads() -> Option<PathBuf> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_Downloads, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    // SAFETY: the path the shell hands back is read once and freed once,
    // as its documentation asks.
    unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None).ok()?;
        let read = path.to_string();
        CoTaskMemFree(Some(path.0 as *const _));
        read.ok().filter(|p| !p.is_empty()).map(PathBuf::from)
    }
}

#[cfg(not(windows))]
fn known_downloads() -> Option<PathBuf> {
    None
}

/// What a file is, by its first bytes, else by its name.
pub fn mime_of(data: &[u8], name: &str) -> String {
    let starts = |magic: &[u8]| data.starts_with(magic);
    let sniffed = if starts(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if starts(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else if starts(b"GIF87a") || starts(b"GIF89a") {
        Some("image/gif")
    } else if data.len() > 12 && &data[..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        Some("image/webp")
    } else if starts(b"%PDF-") {
        Some("application/pdf")
    } else if starts(b"OggS") {
        Some("audio/ogg")
    } else if let Some(sound) = bare_sound(data) {
        Some(sound)
    } else if data.len() > 12 && &data[..4] == b"RIFF" && &data[8..12] == b"WAVE" {
        Some("audio/wav")
    } else if data.len() > 12 && &data[4..8] == b"ftyp" {
        // The brand: a sound of iTunes, a photo of a phone, else a film.
        Some(match &data[8..12] {
            b"M4A " | b"M4B " => "audio/mp4",
            b"qt  " => "video/quicktime",
            b"avif" | b"avis" => "image/avif",
            b"heic" | b"heix" | b"mif1" => "image/heic",
            _ => "video/mp4",
        })
    } else if starts(b"\x1a\x45\xdf\xa3") {
        Some("video/webm")
    } else {
        None
    };
    // A film's container that its name calls a sound (`.m4a`, `.mka`) is one.
    if let Some(mime) = sniffed {
        return played_type(mime, name).unwrap_or_else(|| mime.into());
    }
    if let Some(mime) = played_type("", name) {
        return mime;
    }
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "txt" | "md" | "log" => "text/plain",
        "json" => "application/json",
        "zip" => "application/zip",
        "svg" => "image/svg+xml",
        _ => "application/octet-stream",
    }
    .into()
}

/// A sound that is a stream of frames without a container, by its first
/// bytes behind any ID3 tags: FLAC, AAC in ADTS or MP3.
fn bare_sound(data: &[u8]) -> Option<&'static str> {
    let tags = crate::film::index::after_id3(data);
    match data.get(tags..).unwrap_or_default() {
        [b'f', b'L', b'a', b'C', ..] => Some("audio/flac"),
        // ADTS: twelve bits set and layer 0, a rate there is.
        [0xff, b, c, ..] if b & 0xf6 == 0xf0 && (c >> 2) & 0x0f < 13 => Some("audio/aac"),
        // MP3: eleven bits set and layer III, a version, a bit rate and a
        // rate there are.
        [0xff, b, c, ..]
            if b & 0xe6 == 0xe2 && b & 0x18 != 0x08 && c >> 4 != 15 && c & 0x0c != 0x0c =>
        {
            Some("audio/mpeg")
        }
        _ => data.starts_with(b"ID3").then_some("audio/mpeg"),
    }
}

/// The type a file of a message is played as, if it is a sound or a film:
/// what its sender signed, or by the ending of its name (signed as well)
/// where the type says nothing, as when a system does not know the ending.
/// A sound's ending wins over a film's type: `.m4a` and `.mka` are sounds
/// in a film's container. The web client's `playedType` in `files.ts`, case
/// for case. It only chooses the player: the bytes have to be what it plays.
pub fn played_type(mime: &str, name: &str) -> Option<String> {
    let mime = mime.to_ascii_lowercase();
    let ext = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    let sound = match ext.as_str() {
        "mp3" => Some("audio/mpeg"),
        "m4a" | "m4b" => Some("audio/mp4"),
        "aac" => Some("audio/aac"),
        "ogg" | "oga" | "opus" => Some("audio/ogg"),
        "flac" => Some("audio/flac"),
        "wav" => Some("audio/wav"),
        "weba" => Some("audio/webm"),
        "mka" => Some("audio/x-matroska"),
        _ => None,
    };
    let is = |kind: &str| {
        mime.strip_prefix(kind).is_some_and(|rest| {
            (1..=60).contains(&rest.len())
                && rest
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".+-".contains(&b))
        })
    };
    if is("audio/") {
        return Some(mime);
    }
    if is("video/") {
        return Some(sound.map_or(mime, Into::into));
    }
    if !matches!(
        mime.as_str(),
        "" | "application/octet-stream" | "application/ogg"
    ) {
        return None;
    }
    sound
        .or(match ext.as_str() {
            "mp4" | "m4v" => Some("video/mp4"),
            "mov" => Some("video/quicktime"),
            "mkv" => Some("video/x-matroska"),
            "webm" => Some("video/webm"),
            _ => None,
        })
        .map(Into::into)
}

/// The file without where a photo was taken: in a JPEG the APP1 (EXIF,
/// XMP) and APP13 segments go, except that the orientation is kept by
/// writing a small EXIF of its own; in a PNG the text and eXIf chunks.
/// Anything else, or anything that does not read as its type says, is
/// sent as it is.
pub fn strip_location(data: &[u8], mime: &str) -> Vec<u8> {
    match mime {
        "image/jpeg" => strip_jpeg(data).unwrap_or_else(|| data.to_vec()),
        "image/png" => strip_png(data).unwrap_or_else(|| data.to_vec()),
        _ => data.to_vec(),
    }
}

fn strip_jpeg(data: &[u8]) -> Option<Vec<u8>> {
    if !data.starts_with(&[0xff, 0xd8]) {
        return None;
    }
    let mut kept = Vec::new();
    let mut at = 2;
    let mut orientation: Option<u16> = None;
    loop {
        if data.get(at) != Some(&0xff) {
            return None;
        }
        let marker = *data.get(at + 1)?;
        // Start of scan: the rest is the picture. The orientation goes
        // first, where EXIF belongs.
        if marker == 0xda {
            let mut out = vec![0xff, 0xd8];
            if let Some(o) = orientation.filter(|o| (2..=8).contains(o)) {
                out.extend_from_slice(&orientation_exif(o));
            }
            out.extend_from_slice(&kept);
            out.extend_from_slice(&data[at..]);
            return Some(out);
        }
        let len = usize::from(u16::from_be_bytes([*data.get(at + 2)?, *data.get(at + 3)?]));
        if len < 2 {
            return None;
        }
        let segment = data.get(at..at + 2 + len)?;
        match marker {
            0xe1 => {
                if orientation.is_none() {
                    orientation = exif_orientation(&segment[4..]);
                }
            }
            0xed => {}
            _ => kept.extend_from_slice(segment),
        }
        at += 2 + len;
    }
}

/// The orientation an EXIF block gives, if it gives one.
fn exif_orientation(app1: &[u8]) -> Option<u16> {
    let tiff = app1.strip_prefix(b"Exif\0\0")?;
    let big = match tiff.get(..2)? {
        b"MM" => true,
        b"II" => false,
        _ => return None,
    };
    let u16_at = |at: usize| -> Option<u16> {
        let b = tiff.get(at..at + 2)?;
        Some(if big {
            u16::from_be_bytes([b[0], b[1]])
        } else {
            u16::from_le_bytes([b[0], b[1]])
        })
    };
    let u32_at = |at: usize| -> Option<u32> {
        let b = tiff.get(at..at + 4)?;
        Some(if big {
            u32::from_be_bytes([b[0], b[1], b[2], b[3]])
        } else {
            u32::from_le_bytes([b[0], b[1], b[2], b[3]])
        })
    };
    let ifd = usize::try_from(u32_at(4)?).ok()?;
    let count = usize::from(u16_at(ifd)?).min(512);
    for i in 0..count {
        let entry = ifd + 2 + i * 12;
        if u16_at(entry)? == 0x0112 {
            return u16_at(entry + 8);
        }
    }
    None
}

/// An APP1 segment that says nothing but the orientation.
fn orientation_exif(orientation: u16) -> Vec<u8> {
    let mut tiff = Vec::new();
    tiff.extend_from_slice(b"MM\0\x2a\0\0\0\x08");
    tiff.extend_from_slice(&1u16.to_be_bytes());
    tiff.extend_from_slice(&0x0112u16.to_be_bytes());
    tiff.extend_from_slice(&3u16.to_be_bytes());
    tiff.extend_from_slice(&1u32.to_be_bytes());
    tiff.extend_from_slice(&orientation.to_be_bytes());
    tiff.extend_from_slice(&[0, 0]);
    tiff.extend_from_slice(&0u32.to_be_bytes());
    let mut body = b"Exif\0\0".to_vec();
    body.extend_from_slice(&tiff);
    let len = u16::try_from(body.len() + 2).unwrap_or(u16::MAX);
    let mut out = vec![0xff, 0xe1];
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(&body);
    out
}

fn strip_png(data: &[u8]) -> Option<Vec<u8>> {
    const SIG: &[u8] = b"\x89PNG\r\n\x1a\n";
    if !data.starts_with(SIG) {
        return None;
    }
    let mut out = SIG.to_vec();
    let mut at = SIG.len();
    while at < data.len() {
        let len =
            usize::try_from(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?)).ok()?;
        let kind = data.get(at + 4..at + 8)?;
        let whole = data.get(at..at.checked_add(12)?.checked_add(len)?)?;
        if !matches!(kind, b"tEXt" | b"iTXt" | b"zTXt" | b"eXIf") {
            out.extend_from_slice(whole);
        }
        at += whole.len();
        if kind == b"IEND" {
            break;
        }
    }
    Some(out)
}

/// The path of an upload ticket the server gave, on the server this
/// client talks to: whatever host it names, the file goes to the server
/// it was meant for or nowhere.
pub fn ticket_path(url: &str) -> Option<String> {
    let path = match url.find("://") {
        Some(at) => {
            let rest = &url[at + 3..];
            &rest[rest.find('/')?..]
        }
        None => url,
    };
    let ticket = path.strip_prefix("/api/upload/")?;
    let ok = !ticket.is_empty()
        && ticket.len() <= 128
        && ticket
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    ok.then(|| path.to_owned())
}

/// Sends `data` to the server in pieces of `chunk` bytes to the ticket's
/// `path`, telling `progress` how far it got. `cancel` stops it.
pub async fn send_pieces(
    address: &str,
    path: &str,
    data: &[u8],
    chunk: usize,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u64),
) -> Result<(), String> {
    let chunk = chunk.clamp(16 * 1024, 4 << 20);
    let limits = Limits::new(4096, Duration::from_secs(120));
    let mut at = 0usize;
    let mut tries = 0u32;
    // Every piece twice and a few more: a server that keeps sending the
    // upload back (204, then 409 at 0, then 204 …) does not keep it going.
    let most = (data.len() / chunk).saturating_add(1).saturating_mul(2) + 8;
    let mut sends = 0usize;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        sends += 1;
        if sends > most {
            return Err("the server lost its place".into());
        }
        let end = (at + chunk).min(data.len());
        let piece = &data[at..end];
        let answer = http::put(
            address,
            &format!("{path}?at={at}"),
            "application/octet-stream",
            piece,
            &limits,
        )
        .await;
        match answer {
            Ok(r) if r.status == 201 => {
                progress(data.len() as u64);
                return Ok(());
            }
            Ok(r) if r.status == 204 => {
                at = end;
                tries = 0;
                progress(at as u64);
                if at >= data.len() {
                    return Err("the server did not take the last piece".into());
                }
            }
            Ok(r) if r.status == 409 => {
                // The server says where it is.
                let said = serde_json::from_slice::<serde_json::Value>(&r.body)
                    .ok()
                    .and_then(|v| v.get("at").and_then(|a| a.as_u64()))
                    .and_then(|a| usize::try_from(a).ok())
                    .filter(|a| *a <= data.len());
                tries += 1;
                match said {
                    Some(a) if tries <= 5 => at = a,
                    _ => return Err("the server lost its place".into()),
                }
            }
            Ok(r) if r.status == 404 => return Err("interrupted".into()),
            Ok(r) if r.status == 422 => return Err("damaged on the way".into()),
            other => {
                tries += 1;
                if tries > 5 {
                    return Err(match other {
                        Ok(r) => format!("the server answered {}", r.status),
                        Err(e) => e.to_string(),
                    });
                }
                tokio::time::sleep(Duration::from_millis(500) * tries).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Windows has no `HOME` (Wine passes none on either), so a save
    /// offered from `$HOME` went to the temporary folder there.
    #[test]
    fn home_is_the_systems_own() {
        let env = |name: &str| match name {
            "HOME" => Some("/home/mo".into()),
            "USERPROFILE" => Some(r"C:\Users\Mo".into()),
            _ => None,
        };
        assert_eq!(home_from(false, env), Some(PathBuf::from("/home/mo")));
        assert_eq!(home_from(true, env), Some(PathBuf::from(r"C:\Users\Mo")));
        let only_home = |name: &str| (name == "HOME").then(|| "/home/mo".into());
        assert_eq!(home_from(true, only_home), None);
        assert_eq!(home_from(false, |_| Some("".into())), None);
    }

    #[test]
    fn a_save_goes_to_downloads_else_home_else_temp() {
        let (down, home) = (PathBuf::from("/h/Downloads"), PathBuf::from("/h"));
        let both = |_: &Path| true;
        let only_home = |d: &Path| d == Path::new("/h");
        let neither = |_: &Path| false;
        let pick = |is_dir: &dyn Fn(&Path) -> bool| {
            downloads_from(Some(down.clone()), Some(home.clone()), is_dir)
        };
        assert_eq!(pick(&both), down);
        assert_eq!(pick(&only_home), home);
        assert_eq!(pick(&neither), std::env::temp_dir());
        assert_eq!(downloads_from(None, None, both), std::env::temp_dir());
    }

    /// The Downloads folder Windows' shell names, there and under Wine:
    /// a folder that is there, in the person's own.
    #[cfg(windows)]
    #[test]
    fn windows_offers_the_shells_downloads_folder() {
        let known = known_downloads().expect("the shell names a Downloads folder");
        let home = home().expect("USERPROFILE");
        assert!(known.starts_with(&home), "{known:?} is not in {home:?}");
        assert_eq!(downloads(), known);
        assert!(known.is_dir());
    }

    /// A GIF of 12 by 9 whose second frame says it is 35 000 by 26 000
    /// pixels (found by `attack.rs`): made whole, it asked for 8 GB and
    /// the program was ended. It is the still picture alone now.
    #[test]
    fn a_frame_larger_than_its_gif_is_not_made() {
        let gif = unhex(
            "4749463839610c00090080000000000000000021f90408030000002c0000fa000c00090080005ac80000000209848fa9cbed0fa33c050021f90408030000002c387e186902e2848b1a041850e0e0285225b5ea59cd847f4c588a30c901a4",
        );
        let picture = decode_for(&gif, (4096, 4096), true);
        assert!(picture.is_none_or(|p| p.frames.is_none()));
    }

    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    /// A GIF of `n` frames of `w` by `h`, each `ms` long, each a colour.
    fn gif(n: usize, w: u32, h: u32, ms: u32) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut encoder = image::codecs::gif::GifEncoder::new(&mut out);
            for i in 0..n {
                let colour = image::Rgba([(i * 40 % 256) as u8, 90, 200, 255]);
                let frame = image::Frame::from_parts(
                    image::RgbaImage::from_pixel(w, h, colour),
                    0,
                    0,
                    image::Delay::from_numer_denom_ms(ms, 1),
                );
                encoder.encode_frame(frame).unwrap();
            }
        }
        out
    }

    #[test]
    fn a_gif_that_moves_comes_with_its_frames_and_a_still_one_does_not() {
        let moving = gif(3, 8, 6, 50);
        // Shown in the viewer: three pictures, each as long as it says.
        let picture = decode_for(&moving, (4096, 4096), true).unwrap();
        let frames = picture.frames.as_ref().expect("it moves");
        assert_eq!(frames.rgba.len(), 3);
        assert_eq!((frames.width, frames.height), (8, 6));
        assert_eq!(frames.delays, [50, 50, 50]);
        assert_eq!(frames.rgba[0].len(), 8 * 6 * 4);
        assert_eq!(frames.bytes(), 3 * 8 * 6 * 4);
        // As a thumbnail it stands still, at its first picture.
        assert!(
            decode_for(&moving, (4096, 4096), false)
                .unwrap()
                .frames
                .is_none()
        );
        // One picture is no animation.
        assert!(
            decode_for(&gif(1, 8, 6, 50), (4096, 4096), true)
                .unwrap()
                .frames
                .is_none()
        );
        // A frame asked to be there for no time is kept as a browser keeps it.
        let quick = decode_for(&gif(2, 4, 4, 0), (4096, 4096), true).unwrap();
        assert_eq!(quick.frames.unwrap().delays, [100, 100]);
    }

    #[test]
    fn a_gif_is_kept_to_so_many_frames_and_so_much_room() {
        // More pictures than are kept: the first of them are, and it goes
        // round from there.
        let many = decode_for(&gif(ANIM_FRAMES + 30, 4, 4, 20), (4096, 4096), true).unwrap();
        assert_eq!(many.frames.unwrap().rgba.len(), ANIM_FRAMES);
        // A canvas larger than is animated stands still.
        let wide = gif(2, ANIM_CANVAS + 1, 2, 20);
        assert!(
            decode_for(&wide, (4096, 4096), true)
                .unwrap()
                .frames
                .is_none()
        );
        // Made as small as it is drawn.
        let large = decode_for(&gif(2, 2000, 1000, 20), (4096, 4096), true).unwrap();
        let frames = large.frames.unwrap();
        assert!(frames.width.max(frames.height) <= ANIM_SIDE);
        assert!(frames.bytes() <= ANIM_BYTES as u64);
        // Whatever follows a GIF's header is no panic.
        let mut cut = gif(3, 8, 6, 50);
        cut.truncate(60);
        let _ = decode_for(&cut, (4096, 4096), true);
        let mut damaged = gif(3, 8, 6, 50);
        for b in damaged.iter_mut().skip(40) {
            *b = !*b;
        }
        let _ = decode_for(&damaged, (4096, 4096), true);
    }

    #[test]
    fn paths_are_built_with_care() {
        let thumb = Wanted::Thumb {
            server: "s".into(),
            hash: "a".repeat(64),
        };
        assert_eq!(
            thumb.path("k y").unwrap(),
            format!("/f/{}/thumb?k=k%20y", "a".repeat(64))
        );
        assert!(thumb.path("").is_none());
        let evil = Wanted::Avatar {
            server: "s".into(),
            hash: "../../etc/passwd".into(),
        };
        assert!(evil.path("k").is_none());
        let original = Wanted::Original {
            server: "s".into(),
            hash: "b".repeat(64),
            name: "a b/c\n.png".into(),
        };
        assert!(original.path("k").unwrap().contains("a%20b%2Fc.png"));
    }

    #[test]
    fn tickets_go_to_the_server_they_came_from() {
        assert_eq!(
            ticket_path("/api/upload/abc").as_deref(),
            Some("/api/upload/abc")
        );
        assert_eq!(
            ticket_path("https://elsewhere.org/api/upload/abc").as_deref(),
            Some("/api/upload/abc")
        );
        for bad in [
            "/api/upload/",
            "/f/x",
            "/api/upload/a b",
            "/api/upload/../x",
            "https://x",
        ] {
            assert!(ticket_path(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn names_and_types() {
        assert_eq!(safe_name("../a/b\n.png"), "_a_b_.png");
        assert_eq!(safe_name(""), "file");
        // A name that reads `photoexe.jpg` and is a program: every
        // character that turns text around or breaks the line is taken
        // out, wherever a server's name for a file is shown, asked for or
        // offered as the name to save under.
        assert_eq!(safe_name("photo\u{202E}gpj.exe"), "photo_gpj.exe");
        assert_eq!(cut_name("photo\u{202E}gpj.exe"), "photogpj.exe");
        for c in ('\u{202A}'..='\u{202E}')
            .chain('\u{2066}'..='\u{2069}')
            .chain(['\u{2028}', '\u{2029}'])
        {
            assert!(turns(c));
            assert_eq!(safe_name(&format!("a{c}b.txt")), "a_b.txt", "{c:?}");
            assert_eq!(cut_name(&format!("a{c}b.txt")), "ab.txt", "{c:?}");
            assert_eq!(safe_name(&format!("{c}")), "_");
            assert_eq!(cut_name(&format!("{c}")), "file");
        }
        // What only looks unusual stays: other scripts, and marks that
        // join and do not turn.
        assert_eq!(safe_name("שלום-عربى.txt"), "שלום-عربى.txt");
        assert!(!turns('\u{200D}') && !turns('a'));
        assert_eq!(mime_of(b"\x89PNG\r\n\x1a\nxxxx", "x"), "image/png");
        assert_eq!(mime_of(b"hello", "notes.txt"), "text/plain");
        assert_eq!(mime_of(b"", "x"), "application/octet-stream");
    }

    /// Every sound and film the player plays is sent as one, whatever its
    /// name: a type that said nothing left the tile without its play button.
    #[test]
    fn a_sound_and_a_film_are_sent_as_what_they_are() {
        let dir = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/films"));
        for (file, mime) in [
            ("tone.flac", "audio/flac"),
            ("tone.aac", "audio/aac"),
            ("tone.m4a", "audio/mp4"),
            ("tone.mp3", "audio/mpeg"),
            ("tone.ogg", "audio/ogg"),
            ("tone.opus", "audio/ogg"),
            ("tone-flac.oga", "audio/ogg"),
            ("tone.wav", "audio/wav"),
            ("h264-aac.mp4", "video/mp4"),
            ("h264-mp3.mov", "video/quicktime"),
            ("h264-opus.mkv", "video/webm"),
            ("vp8-vorbis.webm", "video/webm"),
        ] {
            let data = std::fs::read(dir.join(file)).unwrap();
            assert_eq!(mime_of(&data, "x"), mime, "{file} without its name");
            assert_eq!(mime_of(&data, file), mime, "{file}");
        }
        // MP3 without tags, as encoders write it: MPEG-1, 2 and 2.5.
        for b in [0xfb, 0xfa, 0xf3, 0xf2, 0xe3, 0xe2] {
            assert_eq!(mime_of(&[0xff, b, 0x90, 0x64], "x"), "audio/mpeg");
        }
        // Tags do not hide what is behind them.
        let tagged = [&b"ID3\x03\0\0\0\0\0\x02..fLaC"[..], &[0; 8]].concat();
        assert_eq!(mime_of(&tagged, "x"), "audio/flac");
        // A sound in a film's container, by its name.
        assert_eq!(
            mime_of(b"\x1a\x45\xdf\xa3....", "a.mka"),
            "audio/x-matroska"
        );
        // Not sounds or films: UTF-16 text, photos of a phone, a cut head.
        assert_eq!(mime_of(b"\xff\xfeh\0i\0", "x"), "application/octet-stream");
        assert_eq!(mime_of(b"\xff\xfb", "x"), "application/octet-stream");
        assert_eq!(mime_of(b"\0\0\0\x20ftypheic....", "x"), "image/heic");
        assert_eq!(mime_of(b"\0\0\0\x20ftypavif....", "x"), "image/avif");
        assert_eq!(mime_of(b"\xff\xd8\xff\xe0....", "photo.mp3"), "image/jpeg");
    }

    /// The same cases as `client/scripts/files.check.mjs`.
    #[test]
    fn a_file_without_a_type_is_played_by_its_name() {
        for (mime, name, played) in [
            ("audio/mpeg", "x", Some("audio/mpeg")),
            ("Video/MP4", "x", Some("video/mp4")),
            ("application/octet-stream", "song.FLAC", Some("audio/flac")),
            ("", "song.mp3", Some("audio/mpeg")),
            ("", "clip.mkv", Some("video/x-matroska")),
            ("", "clip.mov", Some("video/quicktime")),
            ("application/ogg", "a.ogg", Some("audio/ogg")),
            ("video/mp4", "a.m4a", Some("audio/mp4")),
            ("video/mp4", "a.mp4", Some("video/mp4")),
            ("audio/mp4", "a.mp4", Some("audio/mp4")),
            // Another type stays what it is, whatever the name.
            ("text/html", "a.mp3", None),
            ("image/png", "a.mp4", None),
            ("video/mp4; x=<b>", "a.mp4", None),
            ("video/", "a.mp4", None),
            ("", "mp3", None),
            ("", "a.mp3.exe", None),
            ("", "a.constructor", None),
            ("", "", None),
        ] {
            assert_eq!(
                played_type(mime, name).as_deref(),
                played,
                "{mime:?} {name:?}"
            );
        }
    }

    #[test]
    fn location_is_taken_out_of_photos() {
        // A JPEG with an EXIF that holds an orientation, an APP13, a
        // quantisation table and the start of a scan.
        let mut exif = b"Exif\0\0MM\0\x2a\0\0\0\x08".to_vec();
        exif.extend_from_slice(&[0, 2]);
        exif.extend_from_slice(&[0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, 6, 0, 0]);
        exif.extend_from_slice(&[0x88, 0x25, 0, 4, 0, 0, 0, 1, 0, 0, 0, 0x40]);
        exif.extend_from_slice(&[0, 0, 0, 0]);
        let mut jpeg = vec![0xff, 0xd8, 0xff, 0xe1];
        jpeg.extend_from_slice(&((exif.len() + 2) as u16).to_be_bytes());
        jpeg.extend_from_slice(&exif);
        jpeg.extend_from_slice(&[0xff, 0xed, 0, 4, 1, 2]);
        jpeg.extend_from_slice(&[0xff, 0xdb, 0, 4, 9, 9]);
        jpeg.extend_from_slice(&[0xff, 0xda, 1, 2, 3]);
        let out = strip_location(&jpeg, "image/jpeg");
        assert!(!out.windows(2).any(|w| w == [0x88, 0x25]), "GPS gone");
        assert!(!out.windows(2).any(|w| w == [0xff, 0xed]), "APP13 gone");
        assert!(
            out.windows(4).any(|w| w == [0xff, 0xdb, 0, 4]),
            "tables kept"
        );
        assert_eq!(exif_orientation(&out[6..]), Some(6), "orientation kept");
        // Damaged files are sent as they are, and nothing panics.
        for n in 0..jpeg.len() {
            let _ = strip_location(&jpeg[..n], "image/jpeg");
        }
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        for (kind, body) in [
            (&b"IHDR"[..], &b"0123456789abc"[..]),
            (b"tEXt", b"where"),
            (b"IEND", b""),
        ] {
            png.extend_from_slice(&(body.len() as u32).to_be_bytes());
            png.extend_from_slice(kind);
            png.extend_from_slice(body);
            png.extend_from_slice(&[0, 0, 0, 0]);
        }
        let out = strip_location(&png, "image/png");
        assert!(!out.windows(4).any(|w| w == b"tEXt"));
        assert!(out.windows(4).any(|w| w == b"IHDR"));
        for n in 0..png.len() {
            let _ = strip_location(&png[..n], "image/png");
        }
    }

    #[test]
    fn pictures_are_decoded_within_bounds() {
        let mut png = Vec::new();
        let image = image::RgbaImage::from_pixel(2000, 10, image::Rgba([255, 0, 0, 255]));
        image::DynamicImage::ImageRgba8(image)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let picture = decode(&png, 160).unwrap();
        assert!(picture.width <= 160 && picture.height >= 1);
        assert!(decode(b"not a picture", 160).is_none());
        for n in (0..png.len()).step_by(7) {
            let _ = decode(&png[..n], 160);
        }
    }

    // fix-08: fetching.

    /// A server that answers every request after reading its head, as
    /// `answer` says for the n-th, and counts them.
    fn fake(
        answer: impl Fn(usize) -> Option<Vec<u8>> + Send + Sync + 'static,
    ) -> (String, Arc<AtomicUsize>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = format!("http://{}", listener.local_addr().unwrap());
        let count = Arc::new(AtomicUsize::new(0));
        let counted = count.clone();
        let answer = Arc::new(answer);
        std::thread::spawn(move || {
            for client in listener.incoming().map_while(Result::ok) {
                let n = counted.fetch_add(1, Ordering::SeqCst);
                let answer = answer.clone();
                std::thread::spawn(move || {
                    let mut client = client;
                    let mut head = Vec::new();
                    let mut byte = [0u8; 1];
                    while !head.ends_with(b"\r\n\r\n") {
                        if client.read(&mut byte).unwrap_or(0) == 0 {
                            return;
                        }
                        head.push(byte[0]);
                    }
                    let text = String::from_utf8_lossy(&head).to_ascii_lowercase();
                    let length = text
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    let mut body = vec![0u8; length];
                    let _ = client.read_exact(&mut body);
                    match answer(n) {
                        Some(reply) => {
                            let _ = client.write_all(&reply);
                        }
                        // Never answered.
                        None => std::thread::sleep(Duration::from_secs(120)),
                    }
                });
            }
        });
        (addr, count)
    }

    /// R12-9: a server that answers 204 and then 409 at 0, again and
    /// again, does not keep an upload going for ever.
    #[tokio::test]
    async fn fix08_an_upload_sent_back_again_and_again_ends() {
        let (addr, count) = fake(|n| {
            Some(if n % 2 == 0 {
                b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n".to_vec()
            } else {
                b"HTTP/1.1 409 Conflict\r\nContent-Length: 8\r\nConnection: close\r\n\r\n{\"at\":0}"
                    .to_vec()
            })
        });
        let data = vec![7u8; 64 * 1024];
        let cancel = AtomicBool::new(false);
        let sent = tokio::time::timeout(
            Duration::from_secs(30),
            send_pieces(&addr, "/api/upload/t", &data, 16 * 1024, &cancel, |_| {}),
        )
        .await;
        assert!(matches!(sent, Ok(Err(_))), "{sent:?}");
        assert!(count.load(Ordering::SeqCst) <= 20);
    }

    fn png(side: u32) -> Vec<u8> {
        let mut png = Vec::new();
        let image = image::RgbaImage::from_pixel(side, side, image::Rgba([1, 2, 3, 255]));
        image::DynamicImage::ImageRgba8(image)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        png
    }

    /// R12-8: one server's slow pictures hold up only its own share: the
    /// pictures of another still come.
    #[tokio::test(flavor = "multi_thread")]
    async fn fix08_a_slow_server_does_not_hold_up_the_pictures_of_another() {
        let (slow, _) = fake(|_| None);
        let picture = png(8);
        let (quick, _) = fake(move |_| {
            let mut reply = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                picture.len()
            )
            .into_bytes();
            reply.extend_from_slice(&picture);
            Some(reply)
        });
        let fetcher = Fetcher::default();
        let hash = |n: usize| format!("{n:064x}");
        let mut taken = 0;
        for n in 0..100 {
            let wanted = Wanted::Avatar {
                server: slow.clone(),
                hash: hash(n),
            };
            taken += usize::from(fetcher.picture(slow.clone(), String::new(), wanted, |_, _| {}));
        }
        assert_eq!(taken, SERVER_QUEUED, "one server's share of the queue");
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        for n in 0..3 {
            let wanted = Wanted::Avatar {
                server: quick.clone(),
                hash: hash(n),
            };
            let tx = tx.clone();
            assert!(
                fetcher.picture(quick.clone(), String::new(), wanted, move |_, p| {
                    let _ = tx.send(p.is_some());
                })
            );
        }
        for _ in 0..3 {
            let came = tokio::time::timeout(Duration::from_secs(5), rx.recv()).await;
            assert_eq!(came, Ok(Some(true)), "the other server's picture");
        }
    }

    /// A server that says "too many" (its budget for downloads is spent)
    /// is asked again a second later, a few times, and its picture comes;
    /// one that always says so is given up on.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_server_that_says_too_many_is_asked_again_a_little_later() {
        let picture = png(8);
        let answer = move |n: usize| {
            if n < 2 {
                return Some(
                    b"HTTP/1.1 429 Too Many Requests\r\nRetry-After: 1\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        .to_vec(),
                );
            }
            let mut reply = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                picture.len()
            )
            .into_bytes();
            reply.extend_from_slice(&picture);
            Some(reply)
        };
        let (server, asked) = fake(answer);
        let (never, refused) = fake(|_| {
            Some(
                b"HTTP/1.1 429 Too Many Requests\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    .to_vec(),
            )
        });
        let fetcher = Fetcher::default();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        for address in [&server, &never] {
            let wanted = Wanted::Avatar {
                server: address.clone(),
                hash: "a".repeat(64),
            };
            let tx = tx.clone();
            assert!(
                fetcher.picture(address.clone(), String::new(), wanted, move |w, p| {
                    let _ = tx.send((w.server().to_owned(), p.is_some()));
                })
            );
        }
        let first = tokio::time::timeout(Duration::from_secs(5), rx.recv()).await;
        assert_eq!(
            first,
            Ok(Some((server.clone(), true))),
            "it came, a little later"
        );
        assert_eq!(asked.load(Ordering::SeqCst), 3);
        let second = tokio::time::timeout(Duration::from_secs(15), rx.recv()).await;
        assert_eq!(second, Ok(Some((never.clone(), false))));
        assert_eq!(refused.load(Ordering::SeqCst), SLOWED as usize + 1);
    }

    /// R15-1: a thumbnail is kept at the size it is drawn at: in a box of
    /// 400 × 300 points, at the window's density.
    #[test]
    fn fix08_a_thumbnail_is_decoded_no_larger_than_it_is_drawn() {
        let at = |density: f32| {
            let picture = decode_for(&png(960), thumb_fit(density), false).unwrap();
            (picture.width, picture.height)
        };
        assert_eq!(at(1.0), (300, 300));
        assert_eq!(at(1.5), (450, 450));
        assert_eq!(at(2.0), (600, 600));
        // A scale no desktop gives, or none at all, is held to 1 to 4.
        assert_eq!(at(0.25), (300, 300));
        assert_eq!(at(f32::NAN), (300, 300));
        assert_eq!(at(9.0), (960, 960));
        assert_eq!(thumb_fit(2.0), (800, 600));
        // A larger density than the thumbnails were made for asks for them
        // again; a smaller one does not.
        assert!(set_density(2.0) || density() == 2.0);
        assert!(!set_density(1.0));
        assert!(set_density(1.5));
        assert!(!set_density(f32::NAN));
        assert_eq!(density(), 1.0);
        set_density(2.0);
    }

    #[test]
    fn only_the_four_kinds_of_picture_reach_a_decoder() {
        use image::ImageFormat::{Bmp, Gif, Ico, Jpeg, Png, WebP};
        let small = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            8,
            8,
            image::Rgba([1, 2, 3, 255]),
        ));
        let written = |format| {
            let mut out = Vec::new();
            let picture = match format {
                Jpeg => image::DynamicImage::ImageRgb8(small.to_rgb8()),
                _ => small.clone(),
            };
            picture
                .write_to(&mut std::io::Cursor::new(&mut out), format)
                .unwrap();
            out
        };
        for format in [Png, Jpeg, Gif, WebP] {
            let bytes = written(format);
            assert_eq!(picture_format(&bytes), Some(format));
            let picture = decode(&bytes, 160).unwrap();
            assert_eq!((picture.width, picture.height), (8, 8), "{format:?}");
        }
        // The program is built with decoders for these too, and they are
        // pictures: a server that sends one as a face or a thumbnail finds
        // that no decoder is given it.
        for format in [Bmp, Ico] {
            let bytes = written(format);
            assert!(image::load_from_memory(&bytes).is_ok(), "{format:?}");
            assert_eq!(picture_format(&bytes), None);
            assert!(decode(&bytes, 160).is_none(), "{format:?}");
        }
        // Too short to be anything, and one kind dressed as another.
        for bytes in [&b""[..], b"RIFF", b"RIFF\0\0\0\0WEB", b"GIF8", b"\xff\xd8"] {
            assert_eq!(picture_format(bytes), None);
            assert!(decode(bytes, 160).is_none());
        }
        let mut dressed = b"\x89PNG\r\n\x1a\n".to_vec();
        dressed.extend_from_slice(&written(Bmp));
        assert!(decode(&dressed, 160).is_none());
    }
}
