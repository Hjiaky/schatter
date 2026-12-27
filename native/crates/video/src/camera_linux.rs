//! Cameras on Linux, by way of V4L2: the kernel's own interface, which
//! needs no library. (A program in a sandbox would have to ask the desktop's
//! camera portal; this one is not in one.)
//!
//! The structures are the kernel's (`linux/videodev2.h`), written down here
//! with what this uses of them; their sizes are part of the numbers of the
//! calls, so one laid out wrongly is refused by the kernel, and by the
//! assertions below before that. `tests/v4l2_stand_in.c` holds them against
//! the header itself.
//!
//! Bounds: [`MAX_NODES`] devices are looked at, [`MAX_MODES`] sizes of one,
//! [`BUFFERS`] pictures of it wait in memory the driver shares, and only the
//! newest is read. No thread of its own: whoever looks reads.

use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::mem::size_of;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::{BUSY, DENIED, Found, LOST, Layout, Mode, NONE, Reader, Turn, Want, choose};
use crate::Picture;

const MAX_NODES: usize = 64;
const MAX_MODES: usize = 256;
const BUFFERS: u32 = 4;
/// How long a camera may take for its first picture, and how long it may
/// give none before it counts as gone.
const FIRST_WITHIN: Duration = Duration::from_secs(8);
const NEXT_WITHIN: Duration = Duration::from_secs(5);

const CAPTURE: u32 = 1; // V4L2_BUF_TYPE_VIDEO_CAPTURE
const MMAP: u32 = 1; // V4L2_MEMORY_MMAP
const CAP_CAPTURE: u32 = 0x0000_0001;
const CAP_STREAMING: u32 = 0x0400_0000;
const CAP_DEVICE_CAPS: u32 = 0x8000_0000;
const FRAMESIZE_DISCRETE: u32 = 1;
const FRAME_ERROR: u32 = 0x0040; // V4L2_BUF_FLAG_ERROR

const fn fourcc(name: &[u8; 4]) -> u32 {
    u32::from_le_bytes(*name)
}

/// What a format is called, and how it is read. `JPEG` is what some
/// drivers call `MJPG`.
const FORMATS: [(u32, Layout); 4] = [
    (fourcc(b"NV12"), Layout::Nv12),
    (fourcc(b"YUYV"), Layout::Yuyv),
    (fourcc(b"MJPG"), Layout::Jpeg),
    (fourcc(b"JPEG"), Layout::Jpeg),
];

#[repr(C)]
#[derive(Clone, Copy)]
struct Capability {
    driver: [u8; 16],
    card: [u8; 32],
    bus: [u8; 32],
    version: u32,
    capabilities: u32,
    device_caps: u32,
    reserved: [u32; 3],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct FmtDesc {
    index: u32,
    kind: u32,
    flags: u32,
    description: [u8; 32],
    pixelformat: u32,
    mbus_code: u32,
    reserved: [u32; 3],
}

/// `discrete` is the width and height, or the first two of a range:
/// smallest width, largest width, step, and the same of the height.
#[repr(C)]
#[derive(Clone, Copy)]
struct FrameSize {
    index: u32,
    pixelformat: u32,
    kind: u32,
    values: [u32; 6],
    reserved: [u32; 2],
}

/// `values`: seconds as a fraction, or the first of a range of them (the
/// shortest).
#[repr(C)]
#[derive(Clone, Copy)]
struct FrameInterval {
    index: u32,
    pixelformat: u32,
    width: u32,
    height: u32,
    kind: u32,
    values: [u32; 6],
    reserved: [u32; 2],
}

/// `struct v4l2_format` with its `v4l2_pix_format`: a union of 200 bytes
/// that starts on eight.
#[repr(C, align(8))]
#[derive(Clone, Copy)]
struct Format {
    kind: u32,
    pad: u32,
    width: u32,
    height: u32,
    pixelformat: u32,
    field: u32,
    bytesperline: u32,
    sizeimage: u32,
    rest: [u32; 44],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RequestBuffers {
    count: u32,
    kind: u32,
    memory: u32,
    capabilities: u32,
    flags: u8,
    reserved: [u8; 3],
}

/// `struct v4l2_buffer`, with the offset out of its union (`m`).
#[repr(C, align(8))]
#[derive(Clone, Copy)]
struct Buffer {
    index: u32,
    kind: u32,
    bytesused: u32,
    flags: u32,
    field: u32,
    pad: u32,
    timestamp: [u64; 2],
    timecode: [u32; 4],
    sequence: u32,
    memory: u32,
    offset: u32,
    offset_rest: u32,
    length: u32,
    reserved: [u32; 3],
}

/// `struct v4l2_streamparm` with its `v4l2_captureparm`.
#[repr(C)]
#[derive(Clone, Copy)]
struct StreamParm {
    kind: u32,
    capability: u32,
    mode: u32,
    numerator: u32,
    denominator: u32,
    rest: [u32; 46],
}

/// A structure of a call: plain numbers, for which any bytes are a value.
trait Plain: Copy {
    fn zeroed() -> Self {
        // SAFETY: implemented here only, for structures of integers and
        // arrays of them; all zeroes is a value of each.
        unsafe { std::mem::zeroed() }
    }
}
impl Plain for Capability {}
impl Plain for FmtDesc {}
impl Plain for FrameSize {}
impl Plain for FrameInterval {}
impl Plain for Format {}
impl Plain for RequestBuffers {}
impl Plain for Buffer {}
impl Plain for StreamParm {}
impl Plain for i32 {}

/// The number of a call: whether it reads (2), writes (1) or both, the size
/// of what it is handed, `V`, and its own number.
const fn call<T>(way: u32, number: u32) -> u32 {
    (way << 30) | ((size_of::<T>() as u32) << 16) | ((b'V' as u32) << 8) | number
}
const QUERYCAP: u32 = call::<Capability>(2, 0);
const ENUM_FMT: u32 = call::<FmtDesc>(3, 2);
const S_FMT: u32 = call::<Format>(3, 5);
const REQBUFS: u32 = call::<RequestBuffers>(3, 8);
const QUERYBUF: u32 = call::<Buffer>(3, 9);
const QBUF: u32 = call::<Buffer>(3, 15);
const DQBUF: u32 = call::<Buffer>(3, 17);
const STREAMON: u32 = call::<i32>(1, 18);
const STREAMOFF: u32 = call::<i32>(1, 19);
const S_PARM: u32 = call::<StreamParm>(3, 22);
const ENUM_FRAMESIZES: u32 = call::<FrameSize>(3, 74);
const ENUM_FRAMEINTERVALS: u32 = call::<FrameInterval>(3, 75);

// What the header makes of them on every system of 64 bits.
const _: () = assert!(
    QUERYCAP == 0x8068_5600
        && ENUM_FMT == 0xc040_5602
        && S_FMT == 0xc0d0_5605
        && REQBUFS == 0xc014_5608
        && QUERYBUF == 0xc058_5609
        && QBUF == 0xc058_560f
        && DQBUF == 0xc058_5611
        && STREAMON == 0x4004_5612
        && STREAMOFF == 0x4004_5613
        && S_PARM == 0xc0cc_5616
        && ENUM_FRAMESIZES == 0xc02c_564a
        && ENUM_FRAMEINTERVALS == 0xc034_564b
);

/// Makes the call `number` of a device with `with`. Asked again when a
/// signal came between.
fn ask<T: Plain>(device: &File, number: u32, with: &mut T) -> std::io::Result<()> {
    loop {
        // SAFETY: the descriptor is open for as long as `device` is
        // borrowed. `number` is made from the size of the structure the
        // call takes (`call::<T>`, and every use here names the pair it was
        // made for), which is what the kernel reads and writes: no more
        // than `with` is long. Any bytes are a value of a `Plain`.
        let done = unsafe {
            libc::ioctl(
                device.as_raw_fd(),
                number as _,
                std::ptr::from_mut(with).cast::<c_void>(),
            )
        };
        if done != -1 {
            return Ok(());
        }
        let why = std::io::Error::last_os_error();
        if why.kind() != std::io::ErrorKind::Interrupted {
            return Err(why);
        }
    }
}

fn told(why: &std::io::Error) -> String {
    let word = match why.raw_os_error() {
        Some(libc::EBUSY) => BUSY,
        Some(libc::EACCES | libc::EPERM) => DENIED,
        Some(libc::ENODEV | libc::ENXIO | libc::EIO | libc::ENOENT) => LOST,
        _ => return format!("the camera: {why}"),
    };
    format!("{word}: {why}")
}

fn open(node: &Path) -> std::io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(node)
}

/// The text of a field of the kernel's: up to its first zero.
fn text(field: &[u8]) -> String {
    let end = field.iter().position(|b| *b == 0).unwrap_or(field.len());
    String::from_utf8_lossy(&field[..end]).trim().to_owned()
}

/// The devices there are, in the order of their numbers. The directory they
/// are in is `/dev`, or for a test another.
fn nodes() -> Vec<PathBuf> {
    let dir = std::env::var_os("SCHATTER_V4L2_DIR").map_or_else(|| "/dev".into(), PathBuf::from);
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut numbers: Vec<u32> = entries
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.strip_prefix("video")?.parse().ok())
        .collect();
    numbers.sort_unstable();
    numbers.truncate(MAX_NODES);
    numbers
        .into_iter()
        .map(|n| dir.join(format!("video{n}")))
        .collect()
}

/// The device behind a node, if it is a camera this can read: many cameras
/// have a second node that only tells about the first.
fn camera(node: &Path) -> std::io::Result<Option<(File, Found, Vec<Mode>)>> {
    let device = open(node)?;
    let mut about = Capability::zeroed();
    ask(&device, QUERYCAP, &mut about)?;
    let caps = if about.capabilities & CAP_DEVICE_CAPS != 0 {
        about.device_caps
    } else {
        about.capabilities
    };
    if caps & CAP_CAPTURE == 0 || caps & CAP_STREAMING == 0 {
        return Ok(None);
    }
    let modes = modes(&device);
    if modes.is_empty() {
        return Ok(None);
    }
    let name = text(&about.card);
    let found = Found {
        // Where it is plugged in and what it is, not its number, which is
        // another after the next start.
        id: format!("{} {name}", text(&about.bus)),
        name,
    };
    Ok(Some((device, found, modes)))
}

/// Every camera there is, with the node it is at; two that are the same
/// and in the same place are told apart by a number.
fn all() -> (Vec<(PathBuf, Found)>, Option<std::io::Error>) {
    let mut out: Vec<(PathBuf, Found)> = Vec::new();
    let mut refused = None;
    for node in nodes() {
        match camera(&node) {
            Ok(Some((_, mut found, _))) => {
                let same = |id: &str| out.iter().any(|(_, f)| f.id == id);
                let base = found.id.clone();
                let mut n = 2;
                while same(&found.id) {
                    found.id = format!("{base} #{n}");
                    n += 1;
                }
                out.push((node, found));
            }
            Ok(None) => {}
            Err(why) => refused = Some(why),
        }
    }
    (out, refused)
}

pub(super) fn cameras() -> Vec<Found> {
    all().0.into_iter().map(|(_, found)| found).collect()
}

/// What a device offers, of the formats this reads. A driver answers a
/// question past its last entry with an error; one that never does is not
/// asked for ever.
fn modes(device: &File) -> Vec<Mode> {
    let mut out = Vec::new();
    for index in 0..64 {
        let mut format = FmtDesc::zeroed();
        (format.index, format.kind) = (index, CAPTURE);
        if ask(device, ENUM_FMT, &mut format).is_err() {
            break;
        }
        let Some((_, layout)) = FORMATS.iter().find(|(f, _)| *f == format.pixelformat) else {
            continue;
        };
        for index in 0..64 {
            let mut size = FrameSize::zeroed();
            (size.index, size.pixelformat) = (index, format.pixelformat);
            if ask(device, ENUM_FRAMESIZES, &mut size).is_err() {
                break;
            }
            let ranged = size.kind != FRAMESIZE_DISCRETE;
            let sizes: Vec<(u32, u32)> = if ranged {
                // Any size within a range: the ones that are asked for.
                let [min_w, max_w, _, min_h, max_h, _] = size.values;
                [(640, 360), (640, 480), (1280, 720), (1920, 1080)]
                    .into_iter()
                    .filter(|(w, h)| (min_w..=max_w).contains(w) && (min_h..=max_h).contains(h))
                    .collect()
            } else {
                vec![(size.values[0], size.values[1])]
            };
            for (width, height) in sizes {
                let fps = fastest(device, format.pixelformat, width, height);
                out.push(Mode {
                    layout: *layout,
                    width,
                    height,
                    fps,
                });
                if out.len() >= MAX_MODES {
                    return out;
                }
            }
            if ranged {
                break;
            }
        }
    }
    out
}

/// Pictures a second at most at this size; 0 where the driver does not say.
fn fastest(device: &File, pixelformat: u32, width: u32, height: u32) -> u32 {
    let mut best = 0;
    for index in 0..32 {
        let mut interval = FrameInterval::zeroed();
        (interval.index, interval.pixelformat) = (index, pixelformat);
        (interval.width, interval.height) = (width, height);
        if ask(device, ENUM_FRAMEINTERVALS, &mut interval).is_err() {
            break;
        }
        let [seconds, of, ..] = interval.values;
        best = best.max(of.checked_div(seconds).unwrap_or(0));
        if interval.kind != FRAMESIZE_DISCRETE {
            break;
        }
    }
    best
}

pub(super) struct Camera {
    // Before the device: the memory is let go of first.
    maps: Vec<memmap2::Mmap>,
    device: File,
    layout: Layout,
    size: (u32, u32),
    stride: usize,
    reader: Reader,
    picture: Option<Picture>,
    /// When it last gave a picture that read, or was turned on.
    last: Instant,
    began: bool,
    /// After the device: until it is closed the next one waits.
    _turn: Turn,
}

impl Drop for Camera {
    fn drop(&mut self) {
        let mut kind = CAPTURE as i32;
        let _ = ask(&self.device, STREAMOFF, &mut kind);
    }
}

impl Camera {
    pub fn open(id: &str, want: Want, turn: Turn) -> Result<Self, String> {
        let (found, refused) = all();
        let Some((node, _)) = found.into_iter().find(|(_, f)| id.is_empty() || f.id == id) else {
            // None that may be used is another thing than none.
            return Err(match refused {
                Some(why) if why.kind() == std::io::ErrorKind::PermissionDenied => told(&why),
                _ => NONE.into(),
            });
        };
        let (device, _, modes) = camera(&node).map_err(|e| told(&e))?.ok_or(LOST)?;
        let mode = choose(&modes, want).ok_or("the camera offers no size this can read")?;
        let pixelformat = FORMATS
            .iter()
            .filter(|(_, layout)| *layout == mode.layout)
            .map(|(f, _)| *f)
            .find(|f| offers(&device, *f))
            .ok_or("the camera offers no format this can read")?;

        let mut format = Format::zeroed();
        (format.kind, format.pixelformat) = (CAPTURE, pixelformat);
        (format.width, format.height) = (mode.width, mode.height);
        // Whole pictures, not every other line of one.
        format.field = 1;
        ask(&device, S_FMT, &mut format).map_err(|e| told(&e))?;
        // The driver says what it made of that.
        if format.pixelformat != pixelformat {
            return Err("the camera gives another format than it offered".into());
        }
        crate::bgra_len(format.width, format.height)?;
        let mut rate = StreamParm::zeroed();
        rate.kind = CAPTURE;
        (rate.numerator, rate.denominator) = (1, want.fps.clamp(1, 60));
        // One that keeps its own rate is as good: the share looks as often
        // as it wants.
        let _ = ask(&device, S_PARM, &mut rate);

        let mut buffers = RequestBuffers::zeroed();
        (buffers.count, buffers.kind, buffers.memory) = (BUFFERS, CAPTURE, MMAP);
        ask(&device, REQBUFS, &mut buffers).map_err(|e| told(&e))?;
        let mut maps = Vec::new();
        for index in 0..buffers.count.min(32) {
            let mut buffer = Self::buffer(index);
            ask(&device, QUERYBUF, &mut buffer).map_err(|e| told(&e))?;
            // SAFETY: memory the driver made for this and hands out by this
            // offset and length; it is read as plain bytes, of which any
            // value is a valid one. The driver writes into it only between
            // `QBUF` and `DQBUF`, and it is read only between `DQBUF` and
            // `QBUF` (`look`). A driver that broke that would garble a
            // picture, which is held to nothing.
            let map = unsafe {
                memmap2::MmapOptions::new()
                    .offset(u64::from(buffer.offset))
                    .len(buffer.length as usize)
                    .map(&device)
            };
            maps.push(map.map_err(|e| told(&e))?);
            ask(&device, QBUF, &mut buffer).map_err(|e| told(&e))?;
        }
        if maps.is_empty() {
            return Err("the camera gives no memory for its pictures".into());
        }
        let mut kind = CAPTURE as i32;
        ask(&device, STREAMON, &mut kind).map_err(|e| told(&e))?;
        Ok(Self {
            maps,
            device,
            layout: mode.layout,
            size: (format.width, format.height),
            stride: format.bytesperline as usize,
            reader: Reader::default(),
            picture: None,
            last: Instant::now(),
            began: false,
            _turn: turn,
        })
    }

    fn buffer(index: u32) -> Buffer {
        let mut buffer = Buffer::zeroed();
        (buffer.index, buffer.kind, buffer.memory) = (index, CAPTURE, MMAP);
        buffer
    }

    /// The oldest picture that waits, if one does.
    fn take(&self) -> Result<Option<Buffer>, String> {
        let mut buffer = Self::buffer(0);
        match ask(&self.device, DQBUF, &mut buffer) {
            Ok(()) => Ok(Some(buffer)),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => Ok(None),
            Err(e) => Err(told(&e)),
        }
    }

    fn give_back(&self, taken: &Buffer) -> Result<(), String> {
        let mut buffer = Self::buffer(taken.index);
        ask(&self.device, QBUF, &mut buffer).map_err(|e| told(&e))
    }

    /// Whether something waits within `time`.
    fn wait(&self, time: Duration) {
        let mut poll = libc::pollfd {
            fd: self.device.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one `pollfd`, as is said, of a descriptor that is open.
        unsafe { libc::poll(&mut poll, 1, time.as_millis().min(1000) as i32) };
    }

    pub fn look(&mut self) -> Result<(&Picture, bool), String> {
        loop {
            // Only the newest of those that wait is read.
            let mut newest: Option<Buffer> = None;
            for _ in 0..self.maps.len() {
                let Some(taken) = self.take()? else { break };
                if let Some(older) = newest.replace(taken) {
                    self.give_back(&older)?;
                }
            }
            let mut new = false;
            if let Some(buffer) = newest {
                let bytes = self
                    .maps
                    .get(buffer.index as usize)
                    .and_then(|map| map.get(..buffer.bytesused as usize))
                    .filter(|_| buffer.flags & FRAME_ERROR == 0);
                if let Some(bytes) = bytes {
                    match self.reader.read(self.layout, bytes, self.size, self.stride) {
                        Ok(picture) => {
                            self.picture = Some(picture);
                            (self.last, self.began, new) = (Instant::now(), true, true);
                        }
                        Err(why) => log::debug!("the camera: {why}"),
                    }
                }
                self.give_back(&buffer)?;
            }
            let patience = if self.began {
                NEXT_WITHIN
            } else {
                FIRST_WITHIN
            };
            if self.last.elapsed() > patience {
                return Err(format!("{LOST}: it gives no pictures"));
            }
            if self.picture.is_none() {
                self.wait(Duration::from_millis(200));
                continue;
            }
            return match &self.picture {
                Some(picture) => Ok((picture, new)),
                None => Err(LOST.into()),
            };
        }
    }
}

fn offers(device: &File, pixelformat: u32) -> bool {
    (0..64).any(|index| {
        let mut format = FmtDesc::zeroed();
        (format.index, format.kind) = (index, CAPTURE);
        ask(device, ENUM_FMT, &mut format).is_ok() && format.pixelformat == pixelformat
    })
}
