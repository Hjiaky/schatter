//! Reading the screen under Wayland: the desktop portal asks the person
//! what to share (a monitor or a window) and hands over a PipeWire stream
//! of it, which is read here on a thread of its own.
//!
//! What the stream sends is held to what a picture may be: a size within
//! [`MAX_DIMENSION`], rows that are as long as they say, one of the four
//! layouts of 32 bits a pixel that are asked for; anything else is left
//! out, and only the newest picture is kept.
//!
//! The pictures go round three buffers: the one the share looks at, the
//! newest the stream wrote, and one to write the next into. Nothing is
//! copied while the other thread waits for it.

use std::os::fd::OwnedFd;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ashpd::desktop::PersistMode;
use ashpd::desktop::screencast::{CursorMode, Screencast, SourceType};
use pipewire as pw;
use pw::spa;

use crate::{MAX_DIMENSION, Picture};

/// Whether this is a Wayland session, where X11 cannot see the screen.
pub fn is_wayland() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some_and(|d| !d.is_empty())
        || std::env::var("XDG_SESSION_TYPE").is_ok_and(|t| t.eq_ignore_ascii_case("wayland"))
}

/// The screen (or a window) as the portal shares it. Dropping it ends the
/// stream and the portal's session.
pub struct Portal {
    frames: Arc<Mutex<Frames>>,
    failed: Arc<Mutex<Option<String>>>,
    stop: Arc<AtomicBool>,
    /// The picture of the last look; empty before the first.
    picture: Picture,
}

/// What the stream's thread and the share pass each other.
#[derive(Default)]
struct Frames {
    /// The newest picture of the stream, not looked at yet.
    newest: Option<Picture>,
    /// One the share is done with, to write the next into.
    spare: Option<Picture>,
}

impl Frames {
    /// A buffer to write the next picture into: the spare, or else the
    /// newest, which the next picture takes the place of anyway.
    fn take_buffer(frames: &Mutex<Frames>) -> Picture {
        let mut frames = frames.lock().unwrap_or_else(|e| e.into_inner());
        frames
            .spare
            .take()
            .or_else(|| frames.newest.take())
            .unwrap_or(Picture {
                width: 0,
                height: 0,
                bgra: Vec::new(),
            })
    }

    /// `picture` as the newest; the one it replaces, unseen, is the spare.
    fn put_newest(frames: &Mutex<Frames>, picture: Picture) {
        let mut frames = frames.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(unseen) = frames.newest.replace(picture) {
            frames.spare = Some(unseen);
        }
    }
}

impl Drop for Portal {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Sets `stop` when dropped unless disarmed: every way out of
/// [`Portal::start`] that is not a share ends the portal's session.
struct StopUnlessStarted(Option<Arc<AtomicBool>>);

impl StopUnlessStarted {
    fn started(mut self) {
        self.0 = None;
    }
}

impl Drop for StopUnlessStarted {
    fn drop(&mut self) {
        if let Some(stop) = &self.0 {
            stop.store(true, Ordering::Relaxed);
        }
    }
}

/// Why a share ended, if the stream's change of state from `old` to `new`
/// means it did: an error, or a stream that was connected and is not any
/// more (the desktop's own "stop sharing", a window closed).
fn ended(old: &pw::stream::StreamState, new: &pw::stream::StreamState) -> Option<String> {
    use pw::stream::StreamState;
    match new {
        StreamState::Error(why) => Some(format!("the shared screen failed: {why}")),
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

impl Portal {
    /// Asks the desktop for a screen or window to share. Waits while the
    /// person chooses; `Err` if they do not, or if there is no portal.
    pub fn start(pointer: bool) -> Result<Self, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let guard = StopUnlessStarted(Some(stop.clone()));
        let (chosen_tx, chosen_rx) = std::sync::mpsc::channel::<Result<(OwnedFd, u32), String>>();
        // The portal's session lives as long as this thread waits.
        {
            let stop = stop.clone();
            std::thread::Builder::new()
                .name("portal".into())
                .spawn(move || {
                    let session = pollster::block_on(async {
                        let proxy = Screencast::new().await.map_err(|e| e.to_string())?;
                        let session = proxy.create_session().await.map_err(|e| e.to_string())?;
                        let cursor = if pointer {
                            CursorMode::Embedded
                        } else {
                            CursorMode::Hidden
                        };
                        proxy
                            .select_sources(
                                &session,
                                cursor,
                                SourceType::Monitor | SourceType::Window,
                                false,
                                None,
                                PersistMode::DoNot,
                            )
                            .await
                            .map_err(|e| e.to_string())?;
                        let streams = proxy
                            .start(&session, None)
                            .await
                            .map_err(|e| e.to_string())?
                            .response()
                            .map_err(|e| e.to_string())?;
                        let node = streams
                            .streams()
                            .first()
                            .map(|s| s.pipe_wire_node_id())
                            .ok_or("nothing was chosen")?;
                        let fd = proxy
                            .open_pipe_wire_remote(&session)
                            .await
                            .map_err(|e| e.to_string())?;
                        Ok::<_, String>((proxy, session, fd, node))
                    });
                    match session {
                        Ok((proxy, session, fd, node)) => {
                            let _ = chosen_tx.send(Ok((fd, node)));
                            while !stop.load(Ordering::Relaxed) {
                                std::thread::sleep(Duration::from_millis(200));
                            }
                            let _ = pollster::block_on(session.close());
                            drop(proxy);
                        }
                        Err(why) => {
                            let _ = chosen_tx.send(Err(why));
                        }
                    }
                })
                .map_err(|e| e.to_string())?;
        }
        let (fd, node) = chosen_rx
            .recv()
            .map_err(|_| "the desktop's portal did not answer".to_string())??;
        let frames = Arc::new(Mutex::new(Frames::default()));
        let failed = Arc::new(Mutex::new(None));
        {
            let (frames, failed, stop) = (frames.clone(), failed.clone(), stop.clone());
            std::thread::Builder::new()
                .name("pipewire".into())
                .spawn(move || {
                    let result = stream(fd, node, &frames, &failed, &stop);
                    if let Some(why) = after_stream(result, stop.load(Ordering::Relaxed)) {
                        let mut failed = failed.lock().unwrap_or_else(|e| e.into_inner());
                        failed.get_or_insert(why);
                    }
                })
                .map_err(|e| e.to_string())?;
        }
        guard.started();
        Ok(Self {
            frames,
            failed,
            stop,
            picture: Picture {
                width: 0,
                height: 0,
                bgra: Vec::new(),
            },
        })
    }

    /// The newest picture, and whether it differs from the last look's;
    /// the first one is waited for, five seconds at most.
    pub fn look(&mut self) -> Result<(&Picture, bool), String> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(why) = self
                .failed
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
            {
                return Err(why);
            }
            let newest = self
                .frames
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .newest
                .take();
            if let Some(newest) = newest {
                // A desktop may send the same screen again: that is no
                // change.
                let changed = newest != self.picture;
                let done = std::mem::replace(&mut self.picture, newest);
                let mut frames = self.frames.lock().unwrap_or_else(|e| e.into_inner());
                frames.spare.get_or_insert(done);
                return Ok((&self.picture, changed));
            }
            if !self.picture.bgra.is_empty() {
                return Ok((&self.picture, false));
            }
            if Instant::now() > deadline {
                return Err("the shared screen sends no pictures".into());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// The newest picture, as a picture of its own: see [`Portal::look`].
    pub fn grab(&mut self) -> Result<Picture, String> {
        self.look().map(|(picture, _)| picture.clone())
    }
}

/// Reads the stream until `stop`, putting each picture into `frames`.
fn stream(
    fd: OwnedFd,
    node: u32,
    frames: &Arc<Mutex<Frames>>,
    failed: &Arc<Mutex<Option<String>>>,
    stop: &Arc<AtomicBool>,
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
    let frames = frames.clone();
    let failed = failed.clone();
    let quit = mainloop.downgrade();
    let _listener = stream
        .add_local_listener_with_user_data(format)
        // A stream that ends ends the share: its last picture is not sent
        // on as if it were the screen.
        .state_changed(move |_, _, old, new| {
            if let Some(why) = ended(&old, &new) {
                failed
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .get_or_insert(why);
                if let Some(mainloop) = quit.upgrade() {
                    mainloop.quit();
                }
            }
        })
        .param_changed(|_, format, id, param| {
            let Some(param) = param else { return };
            if id != spa::param::ParamType::Format.as_raw() {
                return;
            }
            let Ok((kind, sub)) = spa::param::format_utils::parse_format(param) else {
                return;
            };
            if kind != spa::param::format::MediaType::Video
                || sub != spa::param::format::MediaSubtype::Raw
            {
                return;
            }
            let _ = format
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .parse(param);
        })
        .process(move |stream, format| {
            let Some(mut buffer) = stream.dequeue_buffer() else {
                return;
            };
            let datas = buffer.datas_mut();
            let Some(data) = datas.first_mut() else {
                return;
            };
            let (size, stride, offset) = {
                let chunk = data.chunk();
                (
                    chunk.size() as usize,
                    chunk.stride(),
                    chunk.offset() as usize,
                )
            };
            let info = *format.lock().unwrap_or_else(|e| e.into_inner());
            let Some(bytes) = data.data() else { return };
            if let Some(frame) = Frame::new(&info, bytes, offset, size, stride) {
                // Written into a buffer of the round, without a lock held.
                let mut into = Frames::take_buffer(&frames);
                frame.write(&mut into);
                Frames::put_newest(&frames, into);
            }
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
            spa::param::video::VideoFormat::RGBA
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
    let values: Vec<u8> = spa::pod::serialize::PodSerializer::serialize(
        std::io::Cursor::new(Vec::new()),
        &spa::pod::Value::Object(formats),
    )
    .map_err(|e| format!("{e:?}"))?
    .0
    .into_inner();
    let mut params = [spa::pod::Pod::from_bytes(&values).ok_or("no format")?];
    stream
        .connect(
            spa::utils::Direction::Input,
            Some(node),
            pw::stream::StreamFlags::AUTOCONNECT | pw::stream::StreamFlags::MAP_BUFFERS,
            &mut params,
        )
        .map_err(|e| e.to_string())?;

    // The loop runs until it is told to stop.
    let weak = mainloop.downgrade();
    let stop = stop.clone();
    let timer = mainloop.loop_().add_timer(move |_| {
        if stop.load(Ordering::Relaxed)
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

/// One frame of the stream, held to what it says it is.
struct Frame<'a> {
    width: u32,
    height: u32,
    /// R G B instead of B G R.
    swap: bool,
    stride: usize,
    bytes: &'a [u8],
}

impl<'a> Frame<'a> {
    /// `None` where the frame is not what its format says, or not one
    /// that is read.
    fn new(
        info: &spa::param::video::VideoInfoRaw,
        bytes: &'a [u8],
        offset: usize,
        size: usize,
        stride: i32,
    ) -> Option<Self> {
        let (width, height) = (info.size().width, info.size().height);
        if width == 0 || height == 0 || width > MAX_DIMENSION || height > MAX_DIMENSION {
            return None;
        }
        let swap = match info.format() {
            spa::param::video::VideoFormat::BGRx | spa::param::video::VideoFormat::BGRA => false,
            spa::param::video::VideoFormat::RGBx | spa::param::video::VideoFormat::RGBA => true,
            _ => return None,
        };
        let row = width as usize * 4;
        let stride = usize::try_from(stride).ok().filter(|s| *s >= row)?;
        let bytes = bytes.get(offset..offset.checked_add(size)?)?;
        let needed = stride.checked_mul(height as usize - 1)?.checked_add(row)?;
        (bytes.len() >= needed).then_some(Self {
            width,
            height,
            swap,
            stride,
            bytes,
        })
    }

    /// As B G R A into `into`, in one pass, its allocation kept where it
    /// is large enough.
    fn write(&self, into: &mut Picture) {
        let row = self.width as usize * 4;
        into.width = self.width;
        into.height = self.height;
        into.bgra.resize(row * self.height as usize, 0);
        for (line, out) in self
            .bytes
            .chunks(self.stride)
            .zip(into.bgra.chunks_exact_mut(row))
        {
            let Some(line) = line.get(..row) else { return };
            let (from, to) = (line.as_chunks::<4>().0, out.as_chunks_mut::<4>().0);
            if self.swap {
                // R G B X, read as a number: X B G R from the top. Moved as
                // words, which the compiler does many at a time.
                for (s, d) in from.iter().zip(to) {
                    let v = u32::from_le_bytes(*s);
                    let bgra = 0xff00_0000 | (v & 0xff00) | ((v & 0xff) << 16) | ((v >> 16) & 0xff);
                    *d = bgra.to_le_bytes();
                }
            } else {
                for (s, d) in from.iter().zip(to) {
                    *d = (u32::from_le_bytes(*s) | 0xff00_0000).to_le_bytes();
                }
            }
        }
    }
}

/// One frame of the stream as a picture of its own, if it is what it says
/// it is.
#[cfg(test)]
fn picture(
    info: &spa::param::video::VideoInfoRaw,
    bytes: &[u8],
    offset: usize,
    size: usize,
    stride: i32,
) -> Option<Picture> {
    let mut into = Picture {
        width: 0,
        height: 0,
        bgra: Vec::new(),
    };
    Frame::new(info, bytes, offset, size, stride)?.write(&mut into);
    Some(into)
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
    }

    #[test]
    fn a_start_that_fails_ends_the_portal_session() {
        let stop = Arc::new(AtomicBool::new(false));
        drop(StopUnlessStarted(Some(stop.clone())));
        assert!(stop.load(Ordering::Relaxed));
        let stop = Arc::new(AtomicBool::new(false));
        StopUnlessStarted(Some(stop.clone())).started();
        assert!(!stop.load(Ordering::Relaxed));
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
    fn pictures_go_round_without_piling_up() {
        let frames = Mutex::new(Frames::default());
        let rgbx = spa::param::video::VideoFormat::RGBx;
        // A stream that sends faster than the share looks: each picture is
        // written over the last one not looked at, and no more than two
        // buffers are ever on the stream's side.
        let mut made = 0;
        for n in 0..5u8 {
            let mut into = Frames::take_buffer(&frames);
            if into.bgra.capacity() == 0 {
                made += 1;
            }
            let bytes = [n; 16];
            Frame::new(&info(rgbx, 2, 2), &bytes, 0, 16, 8)
                .unwrap()
                .write(&mut into);
            Frames::put_newest(&frames, into);
        }
        assert!(made <= 2, "{made} buffers made");
        let newest = frames.lock().unwrap().newest.take().unwrap();
        assert_eq!(&newest.bgra[..4], &[4, 4, 4, 255]);
        // A smaller picture into a buffer that held a larger one is as
        // long as it should be.
        let mut into = Picture {
            width: 4,
            height: 4,
            bgra: vec![7; 64],
        };
        Frame::new(&info(rgbx, 1, 2), &[1u8; 8], 0, 8, 4)
            .unwrap()
            .write(&mut into);
        assert_eq!((into.width, into.height, into.bgra.len()), (1, 2, 8));
        assert_eq!(into.bgra, [1, 1, 1, 255, 1, 1, 1, 255]);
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
