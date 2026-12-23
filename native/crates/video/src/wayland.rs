//! Reading the screen under Wayland: the desktop portal asks the person
//! what to share (a monitor or a window) and hands over a PipeWire stream
//! of it, which is read here.
//!
//! One thread does all of it, from the first question to the portal to the
//! session's closing: it asks, waits for the person (and for nobody else
//! than the share's own stop), reads the stream, and closes the session.
//! Every wait has an end: the portal's answers to a question are waited
//! for 20 seconds, the person's choice 5 minutes, the first picture 10
//! seconds, and a stop ends any of them within a tenth of a second.
//!
//! What the stream sends is held to what a picture may be: a size within
//! [`MAX_DIMENSION`], rows that are as long as they say, one of the eight
//! layouts of 32 bits a pixel that are asked for, memory that is shared
//! (never a DMA-BUF, which cannot be read without the graphics card's own
//! idea of its layout). Memory in a file of its own (`MemFd`) is read from
//! the file, never mapped: a mapping is only as good as the protection and
//! the size it was made with, and a frame read past either kills the
//! program (PipeWire 1.6 maps xdg-desktop-portal-wlr 0.8's buffers with no
//! access at all, as they are not marked readable); a read that comes short
//! is a frame left out. Memory within the buffers' own block (`MemPtr`, as
//! PipeWire allocates for GStreamer's sink) is read where it is: PipeWire
//! maps that block readable and writable whatever the buffer says, and its
//! server holds each such buffer to the block before it hands it over. Only
//! the newest picture is kept, in one buffer that is used again, and it is
//! turned into colours only when it is looked at.

use std::future::Future;
use std::os::fd::{FromRawFd, OwnedFd};
use std::os::unix::fs::FileExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Wake, Waker};
use std::time::{Duration, Instant};

use ashpd::desktop::screencast::{CursorMode, Screencast, SourceType};
use ashpd::desktop::{PersistMode, Session};
use pipewire as pw;
use pw::spa;

use crate::{MAX_DIMENSION, Picture};

/// Whether this is a Wayland session, where X11 cannot see the screen.
pub fn is_wayland() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some_and(|d| !d.is_empty())
        || std::env::var("XDG_SESSION_TYPE").is_ok_and(|t| t.eq_ignore_ascii_case("wayland"))
}

/// How long each wait is.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// The portal's answer to a question that asks nobody.
    pub answer: Duration,
    /// The person's choice.
    pub choose: Duration,
    /// The first picture after the choice.
    pub first: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            answer: Duration::from_secs(20),
            choose: Duration::from_secs(300),
            first: Duration::from_secs(10),
        }
    }
}

/// What a share asks of the desktop.
#[derive(Clone, Debug)]
pub struct Request {
    /// Whether the pointer is in the picture.
    pub pointer: bool,
    /// What the desktop gave to be asked with the next time, so that the
    /// person is not asked again: see [`Portal::restore_token`].
    pub restore: Option<String>,
    /// Set by whoever no longer wants the share: ends any wait, also the
    /// person's choice, and closes the portal's session.
    pub stop: Arc<AtomicBool>,
    pub limits: Limits,
}

impl Request {
    pub fn new(pointer: bool, stop: Arc<AtomicBool>) -> Self {
        Self {
            pointer,
            restore: None,
            stop,
            limits: Limits::default(),
        }
    }
}

/// Whether a restore token is one that can be kept and handed back: what
/// a desktop makes of them is short and plain (a UUID, mostly). A file or a
/// desktop that gives anything else is not believed.
pub fn valid_token(token: &str) -> bool {
    !token.is_empty() && token.len() <= 128 && token.bytes().all(|b| b.is_ascii_graphic())
}

/// What the stream and the portal's thread share.
#[derive(Default)]
struct Shared {
    /// The newest picture as the stream laid it out.
    frame: Mutex<Raw>,
    failed: Mutex<Option<String>>,
    /// Since when the stream has had no format, if it had one: a stream
    /// whose producer is gone is paused and loses its format, and says
    /// nothing else.
    unformed: Mutex<Option<Instant>>,
}

/// How long a stream may be without a format, between one that was and
/// one that is, before it is taken to have ended: a desktop that changes
/// the screen's size takes a moment.
const UNFORMED: Duration = Duration::from_secs(3);

impl Shared {
    fn fail(&self, why: String) {
        self.failed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_or_insert(why);
    }

    fn failure(&self) -> Option<String> {
        self.failed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

/// One frame of the stream, as it came: `seq` counts them.
#[derive(Default)]
struct Raw {
    seq: u64,
    info: spa::param::video::VideoInfoRaw,
    stride: i32,
    bytes: Vec<u8>,
}

/// The screen (or a window) as the portal shares it. Dropping it ends the
/// stream and the portal's session.
pub struct Portal {
    shared: Arc<Shared>,
    done: Arc<AtomicBool>,
    restore: Option<String>,
    first: Duration,
    /// Closed when the thread has ended, the session with it.
    ended: std::sync::mpsc::Receiver<()>,
    /// The last picture made of a frame, and the frame's number: a screen
    /// that has not changed is not made again.
    made: Option<(u64, Picture)>,
}

impl Drop for Portal {
    /// Ends the stream and the session, and waits for the desktop to be told
    /// (two seconds at most): a desktop that is not told keeps showing
    /// that the screen is shared.
    fn drop(&mut self) {
        self.done.store(true, Ordering::Relaxed);
        let _ = self.ended.recv_timeout(Duration::from_secs(3));
    }
}

/// What the thread tells whoever started the share.
type Chosen = Result<Option<String>, String>;

impl Portal {
    /// Asks the desktop for a screen or window to share. Waits while the
    /// person chooses; `Err` if they do not, if the share is stopped
    /// meanwhile, or if there is no portal, with what to tell them.
    pub fn start(request: Request) -> Result<Self, String> {
        let shared = Arc::new(Shared::default());
        let done = Arc::new(AtomicBool::new(false));
        let (chosen_tx, chosen_rx) = std::sync::mpsc::channel::<Chosen>();
        let first = request.limits.first;
        let (end_tx, ended) = std::sync::mpsc::channel::<()>();
        {
            let (shared, done) = (shared.clone(), done.clone());
            let request = request.clone();
            std::thread::Builder::new()
                .name("portal".into())
                .spawn(move || {
                    run(request, &shared, &done, &chosen_tx);
                    drop(end_tx);
                })
                .map_err(|e| e.to_string())?;
        }
        // The thread answers, and ends the session itself when it is
        // told to stop: this only waits for the answer in small steps, so
        // that the share's own stop is heard.
        let restore = loop {
            match chosen_rx.recv_timeout(Duration::from_millis(100)) {
                Ok(answer) => break answer?,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    if request.stop.load(Ordering::Relaxed) {
                        // The thread closes what it has begun.
                        done.store(true, Ordering::Relaxed);
                        let _ = ended.recv_timeout(Duration::from_secs(3));
                        return Err("the share was stopped".into());
                    }
                }
                Err(_) => return Err("the desktop's portal did not answer".into()),
            }
        };
        Ok(Self {
            shared,
            done,
            restore,
            first,
            ended,
            made: None,
        })
    }

    /// What the desktop gave to be asked with the next time, if it did: the
    /// choice is then made again without asking the person. Only the
    /// person's own desktop can say whether a token is still good.
    pub fn restore_token(&self) -> Option<&str> {
        self.restore.as_deref()
    }

    /// The newest picture, and whether it is another than at the last
    /// look; the first one is waited for, as long as [`Limits::first`]
    /// says. A stream that has ended is an error, never its last picture
    /// again.
    pub fn look(&mut self) -> Result<(&Picture, bool), String> {
        let deadline = Instant::now() + self.first;
        loop {
            if let Some(why) = self.shared.failure() {
                return Err(why);
            }
            let had = self.made.as_ref().map(|(seq, _)| *seq);
            let taken = {
                let mut raw = self.shared.frame.lock().unwrap_or_else(|e| e.into_inner());
                if raw.seq == 0 || had == Some(raw.seq) {
                    None
                } else {
                    // The buffer is borrowed while it is looked at, so
                    // that the stream does not wait.
                    Some((
                        raw.seq,
                        raw.info,
                        raw.stride,
                        std::mem::take(&mut raw.bytes),
                    ))
                }
            };
            let mut changed = false;
            if let Some((seq, info, stride, bytes)) = taken {
                let made = picture(&info, &bytes, 0, bytes.len(), stride);
                {
                    let mut raw = self.shared.frame.lock().unwrap_or_else(|e| e.into_inner());
                    if raw.bytes.is_empty() && raw.seq == seq {
                        raw.bytes = bytes;
                    }
                }
                // What the stream sends that is no picture is not shown; a
                // stream that sends nothing else ends the share when the
                // time is up. A desktop that sends the same picture again
                // has not changed.
                let was = self.made.take().map(|(_, was)| was);
                changed = made.is_some() && made != was;
                self.made = made.map(|made| (seq, made));
            }
            if self.made.is_some() {
                break self
                    .made
                    .as_ref()
                    .map(|(_, picture)| (picture, changed))
                    .ok_or_else(|| "the shared screen sends no pictures".into());
            }
            if Instant::now() > deadline {
                return Err("the shared screen sends no pictures".into());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// The newest picture, as one of its own ([`Portal::look`]).
    pub fn grab(&mut self) -> Result<Picture, String> {
        self.look().map(|(picture, _)| picture.clone())
    }
}

/// Why a wait ended without an answer.
enum Cut {
    Stopped,
    TimedOut,
}

struct Unpark(std::thread::Thread);

impl Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

/// Runs `future` on this thread until it is done, `halt` says so, or `limit`
/// has passed: the portal's calls wait for a person or for a desktop that
/// may not be there.
fn until<F: Future>(future: F, halt: &dyn Fn() -> bool, limit: Duration) -> Result<F::Output, Cut> {
    let mut future = std::pin::pin!(future);
    let waker = Waker::from(Arc::new(Unpark(std::thread::current())));
    let mut cx = Context::from_waker(&waker);
    let end = Instant::now() + limit;
    loop {
        if let Poll::Ready(out) = future.as_mut().poll(&mut cx) {
            return Ok(out);
        }
        if halt() {
            return Err(Cut::Stopped);
        }
        if Instant::now() >= end {
            return Err(Cut::TimedOut);
        }
        std::thread::park_timeout(Duration::from_millis(50));
    }
}

const NO_PORTAL: &str = "this desktop has no portal for sharing the screen (xdg-desktop-portal, and the one for this desktop)";

/// What went wrong with a call to the portal, in the person's words.
fn explain(error: ashpd::Error) -> String {
    use ashpd::PortalError as P;
    use ashpd::desktop::ResponseError as R;
    match error {
        ashpd::Error::Response(R::Cancelled) | ashpd::Error::Portal(P::Cancelled(_)) => {
            "no screen was chosen".into()
        }
        ashpd::Error::Response(_) => {
            "the desktop would not share the screen (its compositor may not support it)".into()
        }
        ashpd::Error::Portal(P::NotAllowed(_)) => {
            "the desktop does not let this program share the screen".into()
        }
        ashpd::Error::Portal(P::NotFound(_)) | ashpd::Error::PortalNotFound(_) => NO_PORTAL.into(),
        ashpd::Error::NoResponse => "the desktop's portal sent no answer".into(),
        ashpd::Error::Zbus(e) => bus(&e.to_string()),
        ashpd::Error::Portal(P::ZBus(e)) => bus(&e.to_string()),
        other => cut(&format!("the desktop's portal refused: {other}")),
    }
}

/// A failure of the session bus or of the name on it, in words.
fn bus(text: &str) -> String {
    let has = |what: &[&str]| what.iter().any(|w| text.contains(w));
    if has(&["ServiceUnknown", "NameHasNoOwner", "not provided by any"]) {
        NO_PORTAL.into()
    } else if has(&["NoReply", "Timeout", "timed out"]) {
        "the desktop's portal did not answer".into()
    } else if has(&["No such file", "Connection refused", "address", "Address"]) {
        "the desktop's session bus cannot be reached, so its portal cannot be asked".into()
    } else {
        cut(&format!("the desktop's portal failed: {text}"))
    }
}

fn cut(text: &str) -> String {
    text.chars().take(160).collect()
}

fn stopped(cut: Cut) -> String {
    match cut {
        Cut::Stopped => "the share was stopped".into(),
        Cut::TimedOut => "the desktop's portal did not answer".into(),
    }
}

/// Which pointer to ask for, given what the portal offers: what is wanted
/// if it can be had; where it cannot, what can (a share without the
/// pointer the person asked for is better than none).
pub fn cursor_for(pointer: bool, offered: Option<(bool, bool)>) -> CursorMode {
    let (hidden, embedded) = offered.unwrap_or((true, true));
    match (pointer, hidden, embedded) {
        (true, _, true) => CursorMode::Embedded,
        (true, true, false) => CursorMode::Hidden,
        (false, true, _) => CursorMode::Hidden,
        (false, false, true) => CursorMode::Embedded,
        _ => CursorMode::Hidden,
    }
}

/// The thread: the portal's questions, then the stream, then the session's
/// end.
fn run(request: Request, shared: &Arc<Shared>, done: &Arc<AtomicBool>, tell: &Sender) {
    let flags = [done.clone(), request.stop.clone()];
    let halt = || flags.iter().any(|f| f.load(Ordering::Relaxed));
    let answer = request.limits.answer;
    let proxy = match until(Screencast::new(), &halt, answer) {
        Ok(Ok(proxy)) => proxy,
        Ok(Err(e)) => return drop(tell.send(Err(explain(e)))),
        Err(cut) => return drop(tell.send(Err(stopped(cut)))),
    };
    let session = match until(proxy.create_session(), &halt, answer) {
        Ok(Ok(session)) => session,
        Ok(Err(e)) => return drop(tell.send(Err(explain(e)))),
        Err(cut) => return drop(tell.send(Err(stopped(cut)))),
    };
    let close = |session: &Session<'_, Screencast<'_>>| {
        let _ = until(session.close(), &|| false, Duration::from_secs(2));
    };
    let (fd, node, token) = match ask(&proxy, &session, &request, &halt) {
        Ok(all) => all,
        Err(why) => {
            close(&session);
            let _ = tell.send(Err(why));
            return;
        }
    };
    let _ = tell.send(Ok(token));
    // The stream, until it ends or is told to.
    let result = stream(fd, node, shared, flags.clone());
    if let Some(why) = after_stream(result, halt()) {
        shared.fail(why);
    }
    // The session is closed whatever ended the share: the desktop stops
    // showing that the screen is shared.
    close(&session);
}

type Sender = std::sync::mpsc::Sender<Chosen>;

/// The portal's questions in their order: how the pointer can be had,
/// what to choose from, the choice (with the token of the last one), and
/// the stream's descriptor and node, with the token to ask with next time.
fn ask(
    proxy: &Screencast<'_>,
    session: &Session<'_, Screencast<'_>>,
    request: &Request,
    halt: &dyn Fn() -> bool,
) -> Result<(OwnedFd, u32, Option<String>), String> {
    let answer = request.limits.answer;
    let offered = until(proxy.available_cursor_modes(), halt, answer)
        .ok()
        .and_then(Result::ok)
        .map(|modes| {
            (
                modes.contains(CursorMode::Hidden),
                modes.contains(CursorMode::Embedded),
            )
        });
    let wanted = SourceType::Monitor | SourceType::Window;
    let types = match until(proxy.available_source_types(), halt, answer) {
        Ok(Ok(offered)) if !(offered & wanted).is_empty() => offered & wanted,
        _ => wanted,
    };
    let cursor = cursor_for(request.pointer, offered);
    let restore = request.restore.as_deref().filter(|t| valid_token(t));
    // Asked to be remembered until the person takes it back: the desktop
    // then hands over a token, where it has any to give.
    until(
        proxy.select_sources(
            session,
            cursor,
            types,
            false,
            restore,
            PersistMode::ExplicitlyRevoked,
        ),
        halt,
        answer,
    )
    .map_err(stopped)?
    .map_err(explain)?
    .response()
    .map_err(explain)?;
    let streams = until(proxy.start(session, None), halt, request.limits.choose)
        .map_err(stopped)?
        .map_err(explain)?
        .response()
        .map_err(explain)?;
    let node = streams
        .streams()
        .first()
        .map(|s| s.pipe_wire_node_id())
        // 0 is PipeWire's core and u32::MAX "any": never a screen.
        .filter(|n| *n != 0 && *n != u32::MAX)
        .ok_or("no screen was chosen")?;
    let token = streams
        .restore_token()
        .filter(|t| valid_token(t))
        .map(str::to_owned);
    let fd = until(proxy.open_pipe_wire_remote(session), halt, answer)
        .map_err(stopped)?
        .map_err(explain)?;
    Ok((fd, node, token))
}

/// Why a share ended, if the stream's change of state from `old` to `new`
/// means it did: an error, or a stream that was connected and is not any
/// more (the desktop's own "stop sharing", a window closed).
fn ended(old: &pw::stream::StreamState, new: &pw::stream::StreamState) -> Option<String> {
    use pw::stream::StreamState;
    match new {
        StreamState::Error(why) => Some(cut(&format!("the shared screen failed: {why}"))),
        StreamState::Unconnected if !matches!(old, StreamState::Unconnected) => {
            Some("the desktop ended the share".into())
        }
        _ => None,
    }
}

/// What the stream's thread leaves when it returns: nothing when it was
/// told to stop; else why it ended, never a last picture sent for ever.
fn after_stream(result: Result<(), String>, stopped: bool) -> Option<String> {
    match result {
        Err(why) => Some(why),
        Ok(()) if !stopped => Some("the desktop ended the share".into()),
        Ok(()) => None,
    }
}

/// The layouts of 32 bits a pixel that are read: where blue, green and red
/// are in the four bytes (SPA names the bytes in memory order).
fn order(format: spa::param::video::VideoFormat) -> Option<[usize; 3]> {
    use spa::param::video::VideoFormat as F;
    Some(match format {
        F::BGRx | F::BGRA => [0, 1, 2],
        F::RGBx | F::RGBA => [2, 1, 0],
        F::xRGB | F::ARGB => [3, 2, 1],
        F::xBGR | F::ABGR => [1, 2, 3],
        _ => return None,
    })
}

/// How the bytes of a frame are laid out, if they can be what they say: its
/// size, the bytes of a row, the stride, where its colours are.
struct Layout {
    width: u32,
    height: u32,
    row: usize,
    stride: usize,
    order: [usize; 3],
    /// The bytes a frame needs of what it has.
    needs: usize,
}

fn layout(info: &spa::param::video::VideoInfoRaw, stride: i32) -> Option<Layout> {
    let (width, height) = (info.size().width, info.size().height);
    if width == 0 || height == 0 || width > MAX_DIMENSION || height > MAX_DIMENSION {
        return None;
    }
    let order = order(info.format())?;
    let row = width as usize * 4;
    // A row is no longer than its pixels and a little more: what a card
    // pads to, and what bounds the copy of a frame.
    let stride = usize::try_from(stride)
        .ok()
        .filter(|s| (row..=row + 4096).contains(s))?;
    Some(Layout {
        width,
        height,
        row,
        stride,
        order,
        needs: stride * (height as usize - 1) + row,
    })
}

/// Reads the stream until `halt`, keeping each picture in `shared`.
fn stream(
    fd: OwnedFd,
    node: u32,
    shared: &Arc<Shared>,
    flags: [Arc<AtomicBool>; 2],
) -> Result<(), String> {
    pw::init();
    let mainloop = pw::main_loop::MainLoopRc::new(None).map_err(|e| e.to_string())?;
    let context = pw::context::ContextRc::new(&mainloop, None).map_err(|e| e.to_string())?;
    let core = context.connect_fd_rc(fd, None).map_err(|e| e.to_string())?;
    let stream = pw::stream::StreamRc::new(
        core.clone(),
        "schatter-share",
        pw::properties::properties! {
            *pw::keys::MEDIA_TYPE => "Video",
            *pw::keys::MEDIA_CATEGORY => "Capture",
            *pw::keys::MEDIA_ROLE => "Screen",
        },
    )
    .map_err(|e| e.to_string())?;
    let format = Arc::new(Mutex::new(spa::param::video::VideoInfoRaw::default()));
    let quit = mainloop.downgrade();
    let (for_state, for_process, for_param, for_timer, for_core) = (
        shared.clone(),
        shared.clone(),
        shared.clone(),
        shared.clone(),
        shared.clone(),
    );
    // A connection that breaks is the end of the share, whatever the
    // stream says of it.
    let broken = mainloop.downgrade();
    let _core = core
        .add_listener_local()
        .error(move |id, _seq, res, message| {
            if id == pw::core::PW_ID_CORE {
                for_core.fail(cut(&format!(
                    "the desktop's stream broke: {message} ({res})"
                )));
                if let Some(mainloop) = broken.upgrade() {
                    mainloop.quit();
                }
            }
        })
        .register();
    let _listener = stream
        .add_local_listener_with_user_data(format)
        // A stream that ends ends the share: its last picture is not sent
        // on as if it were the screen.
        .state_changed(move |_, _, old, new| {
            if let Some(why) = ended(&old, &new) {
                for_state.fail(why);
                if let Some(mainloop) = quit.upgrade() {
                    mainloop.quit();
                }
            }
        })
        .param_changed(move |_, format, id, param| {
            if id != spa::param::ParamType::Format.as_raw() {
                return;
            }
            // A format taken back leaves nothing to read frames with.
            let mut info = spa::param::video::VideoInfoRaw::default();
            let mut unformed = for_param.unformed.lock().unwrap_or_else(|e| e.into_inner());
            match param {
                Some(param) => {
                    if let Ok((kind, sub)) = spa::param::format_utils::parse_format(param)
                        && kind == spa::param::format::MediaType::Video
                        && sub == spa::param::format::MediaSubtype::Raw
                    {
                        let _ = info.parse(param);
                    }
                    *unformed = None;
                }
                None => {
                    unformed.get_or_insert_with(Instant::now);
                }
            }
            *format.lock().unwrap_or_else(|e| e.into_inner()) = info;
        })
        .process(move |stream, format| {
            let Some(mut buffer) = stream.dequeue_buffer() else {
                return;
            };
            let Some(data) = buffer.datas_mut().first_mut() else {
                return;
            };
            // Shared memory only (the buffers asked for say so): a
            // DMA-BUF is not read.
            let in_file = data.type_() == spa::buffer::DataType::MemFd;
            if !in_file && data.type_() != spa::buffer::DataType::MemPtr {
                return;
            }
            let (size, stride, offset, corrupted) = {
                let chunk = data.chunk();
                (
                    chunk.size() as usize,
                    chunk.stride(),
                    chunk.offset() as usize,
                    chunk.flags().contains(spa::buffer::ChunkFlags::CORRUPTED),
                )
            };
            if corrupted {
                return;
            }
            let info = *format.lock().unwrap_or_else(|e| e.into_inner());
            let Some(lay) = layout(&info, stride) else {
                return;
            };
            let (fd, mapoffset, maxsize) = {
                let d = data.as_raw();
                (d.fd, d.mapoffset, d.maxsize)
            };
            let Some(at) = frame_at(mapoffset, maxsize, offset, size, lay.needs) else {
                return;
            };
            let mut raw = for_process.frame.lock().unwrap_or_else(|e| e.into_inner());
            if in_file {
                if read_frame(fd, at, lay.needs, &mut raw.bytes).is_err() {
                    // Half a frame is none: the last whole one is not
                    // overwritten with it and taken for new.
                    raw.bytes.clear();
                    return;
                }
            } else {
                // Where it is (`maxsize` bytes at it, never mapped by this
                // stream), the frame within them.
                let Some(frame) = data
                    .data()
                    .and_then(|bytes| bytes.get(offset..offset + lay.needs))
                else {
                    return;
                };
                raw.bytes.clear();
                // A buffer that was big and is not needed is let go.
                if raw.bytes.capacity() > 4 * lay.needs {
                    raw.bytes.shrink_to(lay.needs);
                }
                raw.bytes.extend_from_slice(frame);
            }
            raw.info = info;
            raw.stride = stride;
            raw.seq = raw.seq.wrapping_add(1).max(1);
        })
        .register()
        .map_err(|e| e.to_string())?;

    let formats = spa::pod::object!(
        spa::utils::SpaTypes::ObjectParamFormat,
        spa::param::ParamType::EnumFormat,
        spa::pod::property!(
            spa::param::format::FormatProperties::MediaType,
            Id,
            spa::param::format::MediaType::Video
        ),
        spa::pod::property!(
            spa::param::format::FormatProperties::MediaSubtype,
            Id,
            spa::param::format::MediaSubtype::Raw
        ),
        spa::pod::property!(
            spa::param::format::FormatProperties::VideoFormat,
            Choice,
            Enum,
            Id,
            spa::param::video::VideoFormat::BGRx,
            spa::param::video::VideoFormat::BGRx,
            spa::param::video::VideoFormat::BGRA,
            spa::param::video::VideoFormat::RGBx,
            spa::param::video::VideoFormat::RGBA,
            spa::param::video::VideoFormat::xRGB,
            spa::param::video::VideoFormat::ARGB,
            spa::param::video::VideoFormat::xBGR,
            spa::param::video::VideoFormat::ABGR
        ),
        spa::pod::property!(
            spa::param::format::FormatProperties::VideoSize,
            Choice,
            Range,
            Rectangle,
            spa::utils::Rectangle {
                width: 1920,
                height: 1080
            },
            spa::utils::Rectangle {
                width: 1,
                height: 1
            },
            spa::utils::Rectangle {
                width: MAX_DIMENSION,
                height: MAX_DIMENSION
            }
        ),
        spa::pod::property!(
            spa::param::format::FormatProperties::VideoFramerate,
            Choice,
            Range,
            Fraction,
            spa::utils::Fraction { num: 30, denom: 1 },
            spa::utils::Fraction { num: 0, denom: 1 },
            spa::utils::Fraction { num: 120, denom: 1 }
        ),
    );
    // Buffers of memory that is shared, plain or by file descriptor: a
    // desktop that would give DMA-BUFs gives these instead.
    let memory = (1i32 << spa::sys::SPA_DATA_MemPtr) | (1 << spa::sys::SPA_DATA_MemFd);
    let buffers = spa::pod::object!(
        spa::utils::SpaTypes::ObjectParamBuffers,
        spa::param::ParamType::Buffers,
        spa::pod::Property::new(
            spa::sys::SPA_PARAM_BUFFERS_dataType,
            spa::pod::Value::Int(memory)
        ),
    );
    let serialise = |object| -> Result<Vec<u8>, String> {
        Ok(spa::pod::serialize::PodSerializer::serialize(
            std::io::Cursor::new(Vec::new()),
            &spa::pod::Value::Object(object),
        )
        .map_err(|e| format!("{e:?}"))?
        .0
        .into_inner())
    };
    let (formats, buffers) = (serialise(formats)?, serialise(buffers)?);
    let mut params = [
        spa::pod::Pod::from_bytes(&formats).ok_or("no format")?,
        spa::pod::Pod::from_bytes(&buffers).ok_or("no buffers")?,
    ];
    stream
        .connect(
            spa::utils::Direction::Input,
            Some(node),
            // Not mapped (no MAP_BUFFERS): memory in a file is read from
            // it (`read_frame`).
            pw::stream::StreamFlags::AUTOCONNECT,
            &mut params,
        )
        .map_err(|e| e.to_string())?;

    // The loop runs until it is told to stop.
    let weak = mainloop.downgrade();
    let timer = mainloop.loop_().add_timer(move |_| {
        let gone = for_timer
            .unformed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some_and(|since| since.elapsed() > UNFORMED);
        if gone {
            for_timer.fail("the desktop ended the share".into());
        }
        if (gone || flags.iter().any(|f| f.load(Ordering::Relaxed)))
            && let Some(mainloop) = weak.upgrade()
        {
            mainloop.quit();
        }
    });
    let _ = timer.update_timer(
        Some(Duration::from_millis(100)),
        Some(Duration::from_millis(100)),
    );
    mainloop.run();
    Ok(())
}

/// Where in its file a frame starts, if what the buffer says of it adds
/// up: the frame within the buffer's bytes (`maxsize` of them, from
/// `mapoffset`), and as long as its layout needs.
fn frame_at(mapoffset: u32, maxsize: u32, offset: usize, size: usize, needs: usize) -> Option<u64> {
    let end = offset.checked_add(size)?;
    if end > maxsize as usize || size < needs {
        return None;
    }
    u64::from(mapoffset).checked_add(u64::try_from(offset).ok()?)
}

/// Reads `needs` bytes at `at` of the file a buffer's memory is in, into
/// `into` (whose memory is used again). Read, not mapped: a file that is
/// not one, is shorter than it was said to be, or becomes so meanwhile is
/// an error, never a fault.
fn read_frame(fd: i64, at: u64, needs: usize, into: &mut Vec<u8>) -> std::io::Result<()> {
    let bad = |why: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, why.to_owned());
    let fd = i32::try_from(fd)
        .ok()
        .filter(|fd| *fd >= 0)
        .ok_or_else(|| bad("no file"))?;
    // SAFETY: the descriptor is the buffer's, which PipeWire keeps open
    // while the buffer is taken out of the stream, as it is during this
    // call; it is borrowed here, and never closed (ManuallyDrop).
    let file = std::mem::ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(fd) });
    let meta = file.metadata()?;
    let end = at
        .checked_add(needs as u64)
        .ok_or_else(|| bad("past the end"))?;
    if !meta.is_file() || meta.len() < end {
        return Err(bad("not a file of that size"));
    }
    // A buffer that was big and is not needed is let go.
    if into.capacity() > 4 * needs {
        into.clear();
        into.shrink_to(needs);
    }
    into.resize(needs, 0);
    file.read_exact_at(into, at)
}

/// One frame of the stream as BGRA, if it is what it says it is.
fn picture(
    info: &spa::param::video::VideoInfoRaw,
    bytes: &[u8],
    offset: usize,
    size: usize,
    stride: i32,
) -> Option<Picture> {
    let lay = layout(info, stride)?;
    let frame = bytes.get(offset..offset.checked_add(size)?)?;
    if frame.len() < lay.needs {
        return None;
    }
    let [b, g, r] = lay.order;
    let mut bgra = Vec::with_capacity(lay.row * lay.height as usize);
    for y in 0..lay.height as usize {
        let line = &frame[y * lay.stride..y * lay.stride + lay.row];
        for px in line.as_chunks::<4>().0 {
            bgra.extend_from_slice(&[px[b], px[g], px[r], 255]);
        }
    }
    Some(Picture {
        width: lay.width,
        height: lay.height,
        bgra,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(
        format: spa::param::video::VideoFormat,
        width: u32,
        height: u32,
    ) -> spa::param::video::VideoInfoRaw {
        let mut info = spa::param::video::VideoInfoRaw::new();
        info.set_format(format);
        info.set_size(spa::utils::Rectangle { width, height });
        info
    }

    // fix-09: R13-7, a share whose stream ends, and a start that fails.
    #[test]
    fn a_stream_that_ends_ends_the_share() {
        use pw::stream::StreamState;
        assert!(ended(&StreamState::Streaming, &StreamState::Unconnected).is_some());
        assert!(ended(&StreamState::Paused, &StreamState::Error("gone".into())).is_some());
        assert!(ended(&StreamState::Unconnected, &StreamState::Connecting).is_none());
        assert!(ended(&StreamState::Paused, &StreamState::Streaming).is_none());
        assert!(ended(&StreamState::Unconnected, &StreamState::Unconnected).is_none());
        // The thread returning on its own is an end; told to stop, it is not.
        assert!(after_stream(Ok(()), false).is_some());
        assert!(after_stream(Ok(()), true).is_none());
        assert!(after_stream(Err("x".into()), true).is_some());
        // What a stream says of itself is cut.
        let long = "x".repeat(10_000);
        let why = ended(&StreamState::Paused, &StreamState::Error(long)).unwrap();
        assert!(why.chars().count() <= 160);
    }

    #[test]
    fn a_wait_ends_when_it_is_told_to_and_when_its_time_is_up() {
        let never = std::future::pending::<()>();
        let began = Instant::now();
        assert!(matches!(
            until(never, &|| false, Duration::from_millis(150)),
            Err(Cut::TimedOut)
        ));
        assert!(began.elapsed() < Duration::from_secs(2));
        let flag = AtomicBool::new(false);
        let never = std::future::pending::<()>();
        std::thread::scope(|s| {
            s.spawn(|| {
                std::thread::sleep(Duration::from_millis(100));
                flag.store(true, Ordering::Relaxed);
            });
            assert!(matches!(
                until(
                    never,
                    &|| flag.load(Ordering::Relaxed),
                    Duration::from_secs(30)
                ),
                Err(Cut::Stopped)
            ));
        });
        assert_eq!(until(async { 7 }, &|| true, Duration::ZERO).ok(), Some(7));
    }

    #[test]
    fn restore_tokens_are_believed_only_when_plain_and_short() {
        assert!(valid_token("0a1b2c3d-4e5f-6789-abcd-ef0123456789"));
        assert!(!valid_token(""));
        assert!(!valid_token("has space"));
        assert!(!valid_token("new\nline"));
        assert!(!valid_token("ünïcode"));
        assert!(!valid_token(&"a".repeat(129)));
        assert!(valid_token(&"a".repeat(128)));
    }

    #[test]
    fn the_pointer_asked_for_is_the_one_that_can_be_had() {
        use CursorMode::*;
        // Offered: hidden, embedded.
        assert_eq!(cursor_for(true, Some((true, true))), Embedded);
        assert_eq!(cursor_for(false, Some((true, true))), Hidden);
        // Unknown: both are asked for as wanted.
        assert_eq!(cursor_for(true, None), Embedded);
        assert_eq!(cursor_for(false, None), Hidden);
        // A desktop that only sends the pointer on the side: without it,
        // rather than a share that is refused.
        assert_eq!(cursor_for(true, Some((true, false))), Hidden);
        assert_eq!(cursor_for(true, Some((false, false))), Hidden);
        // One that cannot leave it out: with it.
        assert_eq!(cursor_for(false, Some((false, true))), Embedded);
    }

    #[test]
    fn a_missing_portal_and_a_refusal_are_said_plainly() {
        assert!(bus("ServiceUnknown: no such name").contains("no portal"));
        assert!(bus("org.freedesktop.DBus.Error.NameHasNoOwner").contains("no portal"));
        assert!(bus("NoReply").contains("did not answer"));
        assert!(bus("No such file or directory").contains("session bus"));
        assert!(bus(&"x".repeat(5000)).chars().count() <= 160);
        assert_eq!(
            explain(ashpd::Error::Response(
                ashpd::desktop::ResponseError::Cancelled
            )),
            "no screen was chosen"
        );
        assert!(
            explain(ashpd::Error::Response(ashpd::desktop::ResponseError::Other))
                .contains("would not share")
        );
        assert!(explain(ashpd::Error::NoResponse).contains("no answer"));
    }

    #[test]
    fn frames_are_read_as_they_are_laid_out() {
        // 2 × 2, RGBx, rows of 12 bytes (4 of them padding).
        let mut bytes = vec![0u8; 24];
        bytes[0..4].copy_from_slice(&[10, 20, 30, 0]);
        bytes[12..16].copy_from_slice(&[40, 50, 60, 0]);
        let p = picture(
            &info(spa::param::video::VideoFormat::RGBx, 2, 2),
            &bytes,
            0,
            24,
            12,
        )
        .unwrap();
        assert_eq!((p.width, p.height, p.bgra.len()), (2, 2, 16));
        assert_eq!(&p.bgra[0..4], &[30, 20, 10, 255]);
        assert_eq!(&p.bgra[8..12], &[60, 50, 40, 255]);
        let p = picture(
            &info(spa::param::video::VideoFormat::BGRx, 2, 2),
            &bytes,
            0,
            24,
            12,
        )
        .unwrap();
        assert_eq!(&p.bgra[0..4], &[10, 20, 30, 255]);
    }

    #[test]
    fn every_layout_that_is_asked_for_is_turned_the_right_way() {
        use spa::param::video::VideoFormat as F;
        // One pixel whose red is 1, green 2, blue 3, in each layout, by
        // the names' order of bytes.
        let cases: [(F, [u8; 4]); 8] = [
            (F::BGRx, [3, 2, 1, 0]),
            (F::BGRA, [3, 2, 1, 0]),
            (F::RGBx, [1, 2, 3, 0]),
            (F::RGBA, [1, 2, 3, 0]),
            (F::xRGB, [0, 1, 2, 3]),
            (F::ARGB, [0, 1, 2, 3]),
            (F::xBGR, [0, 3, 2, 1]),
            (F::ABGR, [0, 3, 2, 1]),
        ];
        for (format, bytes) in cases {
            let p = picture(&info(format, 1, 1), &bytes, 0, 4, 4).unwrap();
            assert_eq!(p.bgra, [3, 2, 1, 255], "{format:?}");
        }
    }

    // A buffer the stream hands over is read from its file, and one that is
    // not what it says (no file, too short, a device, shortened while it is
    // read) is a frame left out, never a fault: PipeWire 1.6 maps
    // xdg-desktop-portal-wlr 0.8's buffers with no access, and reading that
    // mapping killed the program.
    #[test]
    fn a_buffer_is_read_from_its_file_and_one_that_cannot_be_is_left_out() {
        use std::os::fd::AsRawFd;
        // Where the frame is: within the buffer, and as long as it needs.
        assert_eq!(frame_at(100, 64, 8, 32, 32), Some(108));
        assert_eq!(frame_at(0, 64, 0, 64, 16), Some(0));
        assert_eq!(frame_at(0, 64, 40, 32, 32), None);
        assert_eq!(frame_at(0, 64, 0, 8, 16), None);
        assert_eq!(frame_at(u32::MAX, u32::MAX, usize::MAX, 2, 1), None);
        assert_eq!(
            frame_at(u32::MAX, u32::MAX, 1, 1, 1),
            Some(u64::from(u32::MAX) + 1)
        );

        let path = std::env::temp_dir().join(format!("schatter-buffer-{}", std::process::id()));
        let content: Vec<u8> = (0..64u8).collect();
        std::fs::write(&path, &content).unwrap();
        let file = std::fs::File::options()
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        let _ = std::fs::remove_file(&path);
        let fd = i64::from(file.as_raw_fd());
        let mut into = Vec::new();
        read_frame(fd, 8, 16, &mut into).unwrap();
        assert_eq!(into, content[8..24]);
        // The buffer is used again, and let go of where it was far bigger.
        let mut big = Vec::with_capacity(1 << 20);
        read_frame(fd, 0, 4, &mut big).unwrap();
        assert_eq!(big, content[..4]);
        assert!(big.capacity() < 1 << 20);
        // Past its end, at an offset that overflows, with no file.
        assert!(read_frame(fd, 60, 16, &mut into).is_err());
        assert!(read_frame(fd, u64::MAX, 16, &mut into).is_err());
        assert!(read_frame(-1, 0, 4, &mut into).is_err());
        assert!(read_frame(i64::from(i32::MAX) + 1, 0, 4, &mut into).is_err());
        // A file shortened after it was handed over.
        file.set_len(10).unwrap();
        assert!(read_frame(fd, 0, 16, &mut into).is_err());
        // What is no file at all: a device, a pipe.
        let null = std::fs::File::open("/dev/null").unwrap();
        assert!(read_frame(i64::from(null.as_raw_fd()), 0, 4, &mut into).is_err());
        let (reader, _writer) = std::io::pipe().unwrap();
        assert!(read_frame(i64::from(reader.as_raw_fd()), 0, 4, &mut into).is_err());
        // The descriptor is borrowed, never closed.
        assert!(file.metadata().is_ok());
    }

    #[test]
    fn frames_that_do_not_add_up_are_left_out() {
        let bytes = vec![0u8; 64];
        let rgbx = spa::param::video::VideoFormat::RGBx;
        // Rows shorter than a row, more rows than bytes, nothing at all, an
        // offset beyond the end, a size beyond what may be, an odd layout.
        assert!(picture(&info(rgbx, 4, 4), &bytes, 0, 64, 8).is_none());
        assert!(picture(&info(rgbx, 4, 5), &bytes, 0, 64, 16).is_none());
        assert!(picture(&info(rgbx, 0, 4), &bytes, 0, 64, 16).is_none());
        assert!(picture(&info(rgbx, 2, 2), &bytes, 60, 64, 8).is_none());
        assert!(picture(&info(rgbx, MAX_DIMENSION + 1, 1), &bytes, 0, 64, 16).is_none());
        assert!(picture(&info(rgbx, 2, 2), &bytes, 0, 64, -8).is_none());
        // Rows with a stride that is far more than a row are no frame: the
        // copy of one is bounded by it.
        assert!(picture(&info(rgbx, 2, 2), &bytes, 0, 64, 1 << 20).is_none());
        assert!(layout(&info(rgbx, 2, 2), i32::MAX).is_none());
        assert!(layout(&info(rgbx, 2, 2), i32::MIN).is_none());
        assert!(
            layout(
                &info(rgbx, MAX_DIMENSION, MAX_DIMENSION),
                4 * MAX_DIMENSION as i32
            )
            .is_some()
        );
        assert!(
            picture(
                &info(spa::param::video::VideoFormat::I420, 2, 2),
                &bytes,
                0,
                64,
                8
            )
            .is_none()
        );
        assert!(picture(&info(rgbx, 4, 4), &bytes, 0, 64, 16).is_some());
    }
}
