//! Windows.Graphics.Capture: what the compositor holds of a monitor or a
//! window, on the GPU, copied once into memory the CPU reads. Windows 10
//! 1903 and later (creating an item from a handle needs that). The pointer
//! is the compositor's to draw or leave out (Windows 10 2004 and later;
//! before, it is always drawn), and so is the yellow border (Windows 11 and
//! later may leave it out; before, it is always drawn).
//!
//! The frame pool is free-threaded and holds two frames: it is asked for
//! the newest when a picture is wanted, nothing calls back into this
//! program but the item's `Closed`, which only sets a flag. A screen that
//! does not change sends no frames; then the last picture is given again.

use std::sync::Arc;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use windows::Foundation::TypedEventHandler;
use windows::Graphics::Capture::{
    Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureAccess,
    GraphicsCaptureAccessKind, GraphicsCaptureItem, GraphicsCaptureSession,
};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::{HMODULE, HWND};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::System::WinRT::Direct3D11::{
    CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::core::Interface;

use super::Fault;
use crate::pixels::{Rect, blank, copy_rows, layout, poll_until};
use crate::{MAX_DIMENSION, Picture};

const FORMAT: DirectXPixelFormat = DirectXPixelFormat::B8G8R8A8UIntNormalized;
/// Frames the pool holds; more are dropped by the compositor, never queued.
const BUFFERS: i32 = 2;
/// How long the first frame of each part may take.
const FIRST: Duration = Duration::from_secs(1);

/// Whether this Windows has Windows.Graphics.Capture, with items made from
/// a monitor's or window's handle. Asked once.
pub fn supported() -> bool {
    static KNOWN: OnceLock<bool> = OnceLock::new();
    *KNOWN.get_or_init(|| {
        super::com();
        GraphicsCaptureSession::IsSupported().unwrap_or(false)
            && windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>().is_ok()
    })
}

/// A Direct3D 11 device, as itself and as WinRT names it.
struct Device {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    winrt: IDirect3DDevice,
}

fn device() -> Result<Device, Fault> {
    let make = |kind: D3D_DRIVER_TYPE| -> windows::core::Result<Device> {
        let mut device = None;
        let mut context = None;
        // SAFETY: out-pointers to locals; no adapter means the default one.
        unsafe {
            D3D11CreateDevice(
                None,
                kind,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
        }
        let (Some(device), Some(context)) = (device, context) else {
            return Err(windows::core::Error::empty());
        };
        let dxgi: IDXGIDevice = device.cast()?;
        // SAFETY: a device made just above.
        let winrt: IDirect3DDevice =
            unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi)? }.cast()?;
        Ok(Device {
            device,
            context,
            winrt,
        })
    };
    make(D3D_DRIVER_TYPE_HARDWARE)
        .or_else(|_| make(D3D_DRIVER_TYPE_WARP))
        .map_err(|e| Fault::lost(format!("no Direct3D 11 device: {e}")))
}

/// Asks once whether the border may be left out. Unpackaged programs are
/// allowed without a prompt where the system knows the question at all;
/// waited for at most two seconds.
fn ask_borderless() {
    static ASKED: OnceLock<()> = OnceLock::new();
    ASKED.get_or_init(|| {
        let Ok(asked) =
            GraphicsCaptureAccess::RequestAccessAsync(GraphicsCaptureAccessKind::Borderless)
        else {
            return;
        };
        let answered = poll_until(Duration::from_secs(2), Duration::from_millis(20), || {
            // 0 is `AsyncStatus::Started`: not answered yet.
            match asked.Status() {
                Ok(status) if status.0 == 0 => None,
                _ => Some(()),
            }
        });
        if answered.is_none() {
            let _ = asked.Cancel();
        }
    });
}

/// One monitor or window being captured.
struct Part {
    /// Kept for as long as it is captured, with its `Closed` handler.
    _item: GraphicsCaptureItem,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    /// The size the pool was made for.
    size: SizeInt32,
    /// Where its top left lies in the picture.
    at: (i32, i32),
    closed: Arc<AtomicBool>,
    staging: Option<(ID3D11Texture2D, u32, u32)>,
}

impl Drop for Part {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

pub struct Capture {
    device: Device,
    parts: Vec<Part>,
    /// The picture as of the last frame of every part.
    canvas: Picture,
    /// A window follows its size; monitors do not change theirs (when one
    /// does, the capture is lost and built again).
    window: bool,
}

fn size_ok(size: SizeInt32) -> bool {
    size.Width > 0
        && size.Height > 0
        && size.Width as u32 <= MAX_DIMENSION
        && size.Height as u32 <= MAX_DIMENSION
}

impl Capture {
    /// The monitors in `list` (handle and place), laid out as they stand.
    pub fn monitors(
        list: &[(windows_sys::Win32::Graphics::Gdi::HMONITOR, Rect)],
        pointer: bool,
        border: bool,
    ) -> Result<Self, Fault> {
        if !supported() {
            return Err(Fault::lost("not on this Windows"));
        }
        let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
            .map_err(Fault::lost)?;
        let mut items = Vec::new();
        for (monitor, rect) in list {
            // SAFETY: a monitor handle the system just listed; a stale one
            // makes this fail.
            let item: GraphicsCaptureItem = unsafe { interop.CreateForMonitor(HMONITOR(*monitor)) }
                .map_err(|e| Fault::lost(format!("monitor: {e}")))?;
            let size = item.Size().map_err(Fault::lost)?;
            if !size_ok(size) {
                return Err(Fault::lost(format!(
                    "a monitor of {}x{}",
                    size.Width, size.Height
                )));
            }
            // The place from the system, the size from the compositor: the
            // same unless this program is not aware of the monitor's scale.
            let place = Rect {
                x: rect.x,
                y: rect.y,
                width: size.Width,
                height: size.Height,
            };
            items.push((item, place));
        }
        let rects: Vec<Rect> = items.iter().map(|(_, r)| *r).collect();
        let (whole, at) = layout(&rects).map_err(Fault::Lost)?;
        let canvas = blank(whole.width as u32, whole.height as u32).map_err(Fault::Lost)?;
        Self::start(
            items.into_iter().map(|(i, _)| i).zip(at).collect(),
            canvas,
            false,
            pointer,
            border,
        )
    }

    /// The window `hwnd` alone.
    pub fn window(
        hwnd: windows_sys::Win32::Foundation::HWND,
        pointer: bool,
        border: bool,
    ) -> Result<Self, Fault> {
        if !supported() {
            return Err(Fault::lost("not on this Windows"));
        }
        let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
            .map_err(Fault::lost)?;
        // SAFETY: a window handle checked just before; one that is gone
        // makes this fail.
        let item: GraphicsCaptureItem = unsafe { interop.CreateForWindow(HWND(hwnd)) }
            .map_err(|e| Fault::lost(format!("window: {e}")))?;
        let size = item.Size().map_err(Fault::lost)?;
        if !size_ok(size) {
            return Err(Fault::lost(format!(
                "a window of {}x{}",
                size.Width, size.Height
            )));
        }
        let canvas = blank(size.Width as u32, size.Height as u32).map_err(Fault::Lost)?;
        Self::start(vec![(item, (0, 0))], canvas, true, pointer, border)
    }

    fn start(
        items: Vec<(GraphicsCaptureItem, (i32, i32))>,
        canvas: Picture,
        window: bool,
        pointer: bool,
        border: bool,
    ) -> Result<Self, Fault> {
        let device = device()?;
        if !border {
            ask_borderless();
        }
        let mut parts = Vec::new();
        for (item, at) in items {
            let size = item.Size().map_err(Fault::lost)?;
            let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
                &device.winrt,
                FORMAT,
                BUFFERS,
                size,
            )
            .map_err(|e| Fault::lost(format!("frame pool: {e}")))?;
            let session = pool.CreateCaptureSession(&item).map_err(Fault::lost)?;
            let closed = Arc::new(AtomicBool::new(false));
            let flag = closed.clone();
            item.Closed(&TypedEventHandler::new(move |_, _| {
                flag.store(true, Ordering::Relaxed);
                Ok(())
            }))
            .map_err(Fault::lost)?;
            // Not on every Windows: there, the pointer and the border are drawn.
            let _ = session.SetIsCursorCaptureEnabled(pointer);
            if !border {
                let _ = session.SetIsBorderRequired(false);
            }
            let part = Part {
                _item: item,
                pool,
                session,
                size,
                at,
                closed,
                staging: None,
            };
            part.session
                .StartCapture()
                .map_err(|e| Fault::lost(format!("start: {e}")))?;
            parts.push(part);
        }
        let mut capture = Capture {
            device,
            parts,
            canvas,
            window,
        };
        // Each part's first picture, so that none starts black.
        for i in 0..capture.parts.len() {
            let frame = poll_until(FIRST, Duration::from_millis(10), || capture.newest(i));
            let Some(frame) = frame else {
                return Err(Fault::lost("no picture came"));
            };
            capture.take(i, frame)?;
        }
        Ok(capture)
    }

    /// The newest frame part `i` holds, if it holds one; older ones go back
    /// to the pool.
    fn newest(&self, i: usize) -> Option<Direct3D11CaptureFrame> {
        let part = self.parts.get(i)?;
        let mut newest: Option<Direct3D11CaptureFrame> = None;
        // At most what the pool holds, and a few that came meanwhile.
        for _ in 0..BUFFERS + 4 {
            match part.pool.TryGetNextFrame() {
                Ok(frame) => {
                    if let Some(older) = newest.replace(frame) {
                        let _ = older.Close();
                    }
                }
                Err(_) => break,
            }
        }
        newest
    }

    /// Copies `frame` of part `i` into the picture: whether that changed it.
    fn take(&mut self, i: usize, frame: Direct3D11CaptureFrame) -> Result<bool, Fault> {
        let copied = self.copy(i, &frame);
        let _ = frame.Close();
        copied
    }

    fn copy(&mut self, i: usize, frame: &Direct3D11CaptureFrame) -> Result<bool, Fault> {
        let content = frame.ContentSize().map_err(Fault::lost)?;
        let surface = frame.Surface().map_err(Fault::lost)?;
        let access: IDirect3DDxgiInterfaceAccess = surface.cast().map_err(Fault::lost)?;
        // SAFETY: the surface of a frame this program holds.
        let texture: ID3D11Texture2D = unsafe { access.GetInterface() }.map_err(Fault::lost)?;
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: fills the description of a texture this program holds.
        unsafe { texture.GetDesc(&mut desc) };
        if desc.Width == 0
            || desc.Height == 0
            || desc.Width > MAX_DIMENSION
            || desc.Height > MAX_DIMENSION
        {
            return Err(Fault::lost(format!(
                "a frame of {}x{}",
                desc.Width, desc.Height
            )));
        }
        let mut resized = false;
        if self.window && size_ok(content) {
            let (w, h) = (content.Width as u32, content.Height as u32);
            if (w, h) != (self.canvas.width, self.canvas.height) {
                self.canvas = blank(w, h).map_err(Fault::Lost)?;
                resized = true;
            }
        }
        let Some(part) = self.parts.get_mut(i) else {
            return Ok(false);
        };
        if !self.window && (content.Width != part.size.Width || content.Height != part.size.Height)
        {
            return Err(Fault::lost("the monitor changed its size"));
        }
        let staging = match &part.staging {
            Some((t, w, h)) if (*w, *h) == (desc.Width, desc.Height) => t.clone(),
            _ => {
                let staging_desc = D3D11_TEXTURE2D_DESC {
                    Width: desc.Width,
                    Height: desc.Height,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: desc.Format,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    Usage: D3D11_USAGE_STAGING,
                    BindFlags: 0,
                    CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                    MiscFlags: 0,
                };
                let mut made = None;
                // SAFETY: a description filled above, an out-pointer to a local.
                unsafe {
                    self.device
                        .device
                        .CreateTexture2D(&staging_desc, None, Some(&mut made))
                }
                .map_err(Fault::lost)?;
                let made = made.ok_or_else(|| Fault::lost("no staging texture"))?;
                part.staging = Some((made.clone(), desc.Width, desc.Height));
                made
            }
        };
        let context = &self.device.context;
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: both textures are this device's and of one size and
        // format; the mapping is read only within the rows it has, and
        // let go of before anything else touches the texture.
        unsafe {
            context.CopyResource(&staging, &texture);
            context
                .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .map_err(|e| Fault::lost(format!("map: {e}")))?;
        }
        let w = (content.Width.max(0) as u32).min(desc.Width);
        let h = (content.Height.max(0) as u32).min(desc.Height);
        let pitch = mapped.RowPitch as usize;
        let copied = if mapped.pData.is_null() {
            Err("an empty mapping".to_string())
        } else {
            // SAFETY: a mapped staging texture holds `RowPitch` bytes for
            // each of its rows, and `h` is at most its height.
            let src = unsafe {
                std::slice::from_raw_parts(mapped.pData as *const u8, pitch * desc.Height as usize)
            };
            copy_rows(src, pitch, w, h, &mut self.canvas, part.at.0, part.at.1)
        };
        // SAFETY: mapped just above.
        unsafe { context.Unmap(&staging, 0) };
        let changed = copied.map_err(Fault::Lost)?;
        // A window that changed its size: the pool follows it.
        if self.window
            && size_ok(content)
            && (content.Width != part.size.Width || content.Height != part.size.Height)
        {
            part.pool
                .Recreate(&self.device.winrt, FORMAT, BUFFERS, content)
                .map_err(Fault::lost)?;
            part.size = content;
        }
        Ok(resized || changed)
    }

    /// Takes the newest frames: whether they changed the picture. The
    /// compositor makes one when something was drawn (or the pointer moved,
    /// where it is shared), also where nobody sees it: a cursor blinking in
    /// a covered window is a frame that shows what the last one showed.
    pub fn look(&mut self) -> Result<bool, Fault> {
        let mut changed = false;
        // SAFETY: a plain question to the device.
        if let Err(e) = unsafe { self.device.device.GetDeviceRemovedReason() } {
            return Err(Fault::lost(format!("the GPU was reset: {e}")));
        }
        for i in 0..self.parts.len() {
            if self.parts[i].closed.load(Ordering::Relaxed) {
                return Err(if self.window {
                    Fault::Gone("the window that was shared is gone".into())
                } else {
                    Fault::lost("a monitor went away")
                });
            }
            if let Some(frame) = self.newest(i) {
                changed |= self.take(i, frame)?;
            }
        }
        Ok(changed)
    }

    pub fn picture(&self) -> &Picture {
        &self.canvas
    }

    pub fn last(self) -> Option<Picture> {
        Some(self.canvas)
    }
}
