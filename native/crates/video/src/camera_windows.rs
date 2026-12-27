//! Cameras on Windows, by way of Media Foundation's source reader, which
//! hands over the pictures as the camera makes them: they are read here
//! (`camera.rs`), so nothing of Windows' decodes or converts them.
//!
//! The source reader waits for each picture, so it has a thread of its own,
//! `camera`, for as long as a [`Camera`] is held; the newest picture lies in
//! one place that both know, and one nobody took is written over. COM and
//! Media Foundation are started on that thread, and nothing of theirs
//! leaves it.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::E_ACCESSDENIED;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::core::{GUID, PWSTR};

use super::{BUSY, DENIED, Found, LOST, Layout, Mode, NONE, Reader, Turn, Want, choose};
use crate::Picture;
use crate::mf::Session;

/// Sizes of one camera that are looked at, cameras, and UTF-16 units of a
/// text of one.
const MAX_MODES: u32 = 256;
const MAX_FOUND: u32 = 16;
const MAX_TEXT: u32 = 1024;
const FIRST_WITHIN: Duration = Duration::from_secs(8);
const NEXT_WITHIN: Duration = Duration::from_secs(5);
/// The first stream of pictures a source has.
const STREAM: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

const FORMATS: [(GUID, Layout); 3] = [
    (MFVideoFormat_NV12, Layout::Nv12),
    (MFVideoFormat_YUY2, Layout::Yuyv),
    (MFVideoFormat_MJPG, Layout::Jpeg),
];

fn told(why: &windows::core::Error) -> String {
    /// `ERROR_SHARING_VIOLATION` and `ERROR_BUSY`, as results.
    const TAKEN: [u32; 2] = [0x8007_0020, 0x8007_00aa];
    let code = why.code();
    let word = if code == E_ACCESSDENIED {
        DENIED
    } else if TAKEN.contains(&(code.0 as u32))
        || code == MF_E_VIDEO_RECORDING_DEVICE_PREEMPTED
        || code == MF_E_HW_MFT_FAILED_START_STREAMING
    {
        BUSY
    } else if code == MF_E_VIDEO_RECORDING_DEVICE_INVALIDATED {
        LOST
    } else {
        return format!("the camera: {why}");
    };
    format!("{word}: {why}")
}

fn text(activate: &IMFActivate, which: &GUID) -> Option<String> {
    let mut text = PWSTR::null();
    let mut len = 0u32;
    // SAFETY: a string the attribute store allocates, read up to its length
    // (bounded) and freed.
    unsafe {
        activate
            .GetAllocatedString(which, &mut text, &mut len)
            .ok()?;
        if text.is_null() {
            return None;
        }
        let units = std::slice::from_raw_parts(text.0, len.min(MAX_TEXT) as usize);
        let read = String::from_utf16_lossy(units);
        CoTaskMemFree(Some(text.0 as *const c_void));
        Some(read)
    }
}

/// The cameras Windows lists. Needs a [`Session`] on this thread.
fn listed() -> windows::core::Result<Vec<(IMFActivate, Found)>> {
    let mut attributes: Option<IMFAttributes> = None;
    let mut array: *mut Option<IMFActivate> = std::ptr::null_mut();
    let mut count = 0u32;
    // SAFETY: the out pointers are this frame's; the array is read below as
    // `MFEnumDeviceSources` documents it and freed with `CoTaskMemFree`.
    unsafe {
        MFCreateAttributes(&mut attributes, 1)?;
        if let Some(attributes) = &attributes {
            attributes.SetGUID(
                &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
                &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
            )?;
        }
        MFEnumDeviceSources(attributes.as_ref(), &mut array, &mut count)?;
    }
    let mut out = Vec::new();
    if !array.is_null() {
        for i in 0..count {
            // SAFETY: `count` entries, each a reference that is now ours.
            let entry = unsafe { std::ptr::read(array.add(i as usize)) };
            if i < MAX_FOUND
                && let Some(activate) = entry
                && let Some(id) = text(
                    &activate,
                    &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK,
                )
            {
                let name = text(&activate, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME);
                let name = name.unwrap_or_default();
                out.push((activate, Found { id, name }));
            }
        }
        // SAFETY: the array `MFEnumDeviceSources` allocated, its entries
        // taken.
        unsafe { CoTaskMemFree(Some(array as *const c_void)) };
    }
    Ok(out)
}

pub(super) fn cameras() -> Vec<Found> {
    // Not on the caller's thread, whose COM is its own affair (a window's
    // is of another kind).
    std::thread::spawn(|| {
        let _session = Session::start().ok()?;
        let found = listed().ok()?;
        Some(found.into_iter().map(|(_, found)| found).collect())
    })
    .join()
    .ok()
    .flatten()
    .unwrap_or_default()
}

/// What the thread hands over: the newest picture, or why there are none.
#[derive(Default)]
struct Slot {
    newest: Mutex<Option<Result<Picture, String>>>,
    came: Condvar,
    stop: AtomicBool,
}

impl Slot {
    fn put(&self, news: Result<Picture, String>) {
        *self.newest.lock().unwrap_or_else(|e| e.into_inner()) = Some(news);
        self.came.notify_all();
    }
}

pub(super) struct Camera {
    slot: Arc<Slot>,
    picture: Option<Picture>,
    last: Instant,
}

impl Drop for Camera {
    fn drop(&mut self) {
        // The thread sees it after the picture it waits for, and lets go of
        // the camera then.
        self.slot.stop.store(true, Ordering::Relaxed);
    }
}

impl Camera {
    pub fn open(id: &str, want: Want, turn: Turn) -> Result<Self, String> {
        let slot = Arc::new(Slot::default());
        let (there, id) = (slot.clone(), id.to_owned());
        std::thread::Builder::new()
            .name("camera".into())
            .spawn(move || {
                // Until Windows was given it back the next one waits.
                let _turn = turn;
                if let Err(why) = film(&there, &id, want) {
                    there.put(Err(why));
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            slot,
            picture: None,
            last: Instant::now(),
        })
    }

    pub fn look(&mut self) -> Result<(&Picture, bool), String> {
        let mut newest = self.slot.newest.lock().unwrap_or_else(|e| e.into_inner());
        if self.picture.is_none() {
            // The first: waited for.
            while newest.is_none() && self.last.elapsed() < FIRST_WITHIN {
                newest = self
                    .slot
                    .came
                    .wait_timeout(newest, Duration::from_millis(200))
                    .unwrap_or_else(|e| e.into_inner())
                    .0;
            }
        }
        let new = match newest.take() {
            Some(Ok(picture)) => {
                self.picture = Some(picture);
                self.last = Instant::now();
                true
            }
            Some(Err(why)) => return Err(why),
            None => false,
        };
        drop(newest);
        match &self.picture {
            Some(picture) if self.last.elapsed() <= NEXT_WITHIN => Ok((picture, new)),
            _ => Err(format!("{LOST}: it gives no pictures")),
        }
    }
}

/// On the `camera` thread: turns the camera on and puts what it gives into
/// `slot`, until nobody wants it any more or it fails.
fn film(slot: &Slot, id: &str, want: Want) -> Result<(), String> {
    let _session = Session::start()?;
    let found = listed().map_err(|e| told(&e))?;
    let (activate, _) = found
        .into_iter()
        .find(|(_, f)| id.is_empty() || f.id == id)
        .ok_or(NONE)?;
    let done = read(slot, &activate, want);
    // SAFETY: lets go of the source `ActivateObject` made, if it did.
    let _ = unsafe { activate.ShutdownObject() };
    done
}

fn read(slot: &Slot, activate: &IMFActivate, want: Want) -> Result<(), String> {
    // SAFETY: COM calls on objects of this thread, with arguments that live
    // through each call.
    let reader = unsafe {
        activate
            .ActivateObject::<IMFMediaSource>()
            .and_then(|source| MFCreateSourceReaderFromMediaSource(&source, None))
    }
    .map_err(|e| told(&e))?;
    let modes = modes(&reader);
    let plain: Vec<Mode> = modes.iter().map(|(_, mode)| *mode).collect();
    let mode = choose(&plain, want).ok_or("the camera offers no size this can read")?;
    let (kind, _) = modes
        .iter()
        .find(|(_, m)| *m == mode)
        .ok_or("the camera offers no size this can read")?;
    // SAFETY: as above.
    unsafe { reader.SetCurrentMediaType(STREAM, None, kind) }.map_err(|e| told(&e))?;
    // SAFETY: an attribute, read; a negative one says that the rows come
    // from the bottom, which none of these formats does.
    let stride = unsafe { kind.GetUINT32(&MF_MT_DEFAULT_STRIDE) }.unwrap_or(0) as i32;
    let stride = usize::try_from(stride).unwrap_or(0);
    let mut pictures = Reader::default();
    while !slot.stop.load(Ordering::Relaxed) {
        let mut flags = 0u32;
        let mut sample: Option<IMFSample> = None;
        // SAFETY: the out pointers are this frame's. It returns when there
        // is a picture, or with what went wrong.
        unsafe { reader.ReadSample(STREAM, 0, None, Some(&mut flags), None, Some(&mut sample)) }
            .map_err(|e| told(&e))?;
        let ended = MF_SOURCE_READERF_ERROR.0 | MF_SOURCE_READERF_ENDOFSTREAM.0;
        if flags & ended as u32 != 0 {
            return Err(LOST.into());
        }
        let Some(sample) = sample else { continue };
        let picture = bytes(&sample, |data| {
            pictures.read(mode.layout, data, (mode.width, mode.height), stride)
        });
        match picture {
            Ok(Ok(picture)) => slot.put(Ok(picture)),
            Ok(Err(why)) => log::debug!("the camera: {why}"),
            Err(e) => return Err(told(&e)),
        }
    }
    Ok(())
}

/// Hands `with` the bytes of a sample.
fn bytes<R>(sample: &IMFSample, with: impl FnOnce(&[u8]) -> R) -> windows::core::Result<R> {
    // SAFETY: the buffer is locked while its bytes are borrowed, and the
    // length is the one it says it holds.
    unsafe {
        let buffer = sample.ConvertToContiguousBuffer()?;
        let mut at: *mut u8 = std::ptr::null_mut();
        let mut len = 0u32;
        buffer.Lock(&mut at, None, Some(&mut len))?;
        let read = with(if at.is_null() {
            &[]
        } else {
            std::slice::from_raw_parts(at, len as usize)
        });
        buffer.Unlock()?;
        Ok(read)
    }
}

/// What a camera offers, of the formats this reads.
fn modes(reader: &IMFSourceReader) -> Vec<(IMFMediaType, Mode)> {
    let mut out = Vec::new();
    for index in 0..MAX_MODES {
        // SAFETY: COM calls on objects of this thread; past the last entry
        // the first of them is an error.
        let Ok(kind) = (unsafe { reader.GetNativeMediaType(STREAM, index) }) else {
            break;
        };
        // SAFETY: attributes, read. Two halves of 64 bits each: width and
        // height, pictures and seconds.
        let read = unsafe {
            (
                kind.GetGUID(&MF_MT_SUBTYPE),
                kind.GetUINT64(&MF_MT_FRAME_SIZE),
                kind.GetUINT64(&MF_MT_FRAME_RATE),
            )
        };
        let (Ok(format), Ok(size), rate) = read else {
            continue;
        };
        let Some((_, layout)) = FORMATS.iter().find(|(f, _)| *f == format) else {
            continue;
        };
        let halves = |n: u64| ((n >> 32) as u32, n as u32);
        let (width, height) = halves(size);
        let (pictures, seconds) = rate.map_or((0, 0), halves);
        out.push((
            kind,
            Mode {
                layout: *layout,
                width,
                height,
                fps: pictures.checked_div(seconds).unwrap_or(0),
            },
        ));
    }
    out
}
