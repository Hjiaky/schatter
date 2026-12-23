//! DXGI desktop duplication: a monitor as its GPU shows it, copied once
//! into memory the CPU reads. Windows 8 and later. Not for windows, and not
//! for a monitor turned on its side (refused here: GDI reads those). The
//! pointer is not in the picture; DXGI says where it is and hands over its
//! shape, and it is drawn here (`pixels::draw_pointer`).
//!
//! Each monitor has a device of its own, on the adapter it is attached to.
//! A frame is asked for without waiting (but the first, up to a second):
//! when none came, the screen did not change and the last picture is given
//! again. `DXGI_ERROR_ACCESS_LOST` (a mode change, a prompt or the lock
//! screen, a GPU reset) is a lost capture, built again by the caller.

use std::time::Duration;

use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_MODE_ROTATION_IDENTITY, DXGI_MODE_ROTATION_UNSPECIFIED, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ERROR_NOT_FOUND, DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO,
    DXGI_OUTDUPL_POINTER_SHAPE_INFO, IDXGIAdapter1, IDXGIFactory1, IDXGIOutput1,
    IDXGIOutputDuplication, IDXGIResource,
};
use windows::core::Interface;

use super::Fault;
use crate::pixels::{MAX_POINTER, Rect, Shape, blank, copy_rows, draw_pointer, layout, poll_until};
use crate::{MAX_DIMENSION, Picture};

/// How long the first frame of each monitor may take.
const FIRST: Duration = Duration::from_secs(1);
/// The most of a pointer's shape taken: a colour pointer of the largest
/// size drawn.
const MAX_SHAPE: u32 = MAX_POINTER * MAX_POINTER * 4;

/// One monitor being duplicated.
struct Part {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    duplication: IDXGIOutputDuplication,
    /// Where the monitor stands on the desktop, and where its top left lies
    /// in the picture.
    desktop: Rect,
    at: (i32, i32),
    staging: Option<(ID3D11Texture2D, u32, u32)>,
}

/// The pointer as DXGI last said it was.
#[derive(Default)]
struct Pointer {
    shape: Vec<u8>,
    kind: Option<Shape>,
    width: u32,
    height: u32,
    pitch: u32,
    /// Where its top left is, in the picture, and which part said so.
    at: (i32, i32),
    on: Option<usize>,
    /// It moved, came, went or looks otherwise since it was drawn last.
    changed: bool,
}

pub struct Capture {
    parts: Vec<Part>,
    canvas: Picture,
    /// The canvas with the pointer drawn in, as of the last look: only
    /// where the pointer is shared.
    shown: Option<Picture>,
    pointer: Option<Pointer>,
}

/// Lets go of a frame DXGI handed over, however the copy ends.
struct Held(IDXGIOutputDuplication);

impl Drop for Held {
    fn drop(&mut self) {
        // SAFETY: made only after a frame was acquired from this duplication.
        let _ = unsafe { self.0.ReleaseFrame() };
    }
}

/// The adapter and output that show `monitor`.
fn output_of(
    monitor: windows_sys::Win32::Graphics::Gdi::HMONITOR,
) -> Result<(IDXGIAdapter1, IDXGIOutput1, Rect), Fault> {
    // SAFETY: plain factory calls; every index is asked until DXGI says
    // there is no more (bounded below as well).
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().map_err(Fault::lost)?;
        for a in 0..16 {
            let adapter = match factory.EnumAdapters1(a) {
                Ok(adapter) => adapter,
                Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
                Err(e) => return Err(Fault::lost(e)),
            };
            for o in 0..16 {
                let output = match adapter.EnumOutputs(o) {
                    Ok(output) => output,
                    Err(_) => break,
                };
                let Ok(desc) = output.GetDesc() else {
                    continue;
                };
                if desc.Monitor.0 != monitor || !desc.AttachedToDesktop.as_bool() {
                    continue;
                }
                if desc.Rotation != DXGI_MODE_ROTATION_IDENTITY
                    && desc.Rotation != DXGI_MODE_ROTATION_UNSPECIFIED
                {
                    return Err(Fault::lost("a monitor turned on its side"));
                }
                let r = desc.DesktopCoordinates;
                let rect = Rect {
                    x: r.left,
                    y: r.top,
                    width: r.right.saturating_sub(r.left),
                    height: r.bottom.saturating_sub(r.top),
                };
                let output: IDXGIOutput1 = output.cast().map_err(Fault::lost)?;
                return Ok((adapter, output, rect));
            }
        }
    }
    Err(Fault::lost("DXGI does not show that monitor"))
}

impl Capture {
    /// The monitors in `list` (handle and place), laid out as they stand.
    pub fn monitors(
        list: &[(windows_sys::Win32::Graphics::Gdi::HMONITOR, Rect)],
        pointer: bool,
    ) -> Result<Self, Fault> {
        let mut parts = Vec::new();
        for (monitor, _) in list {
            let (adapter, output, desktop) = output_of(*monitor)?;
            let mut device = None;
            let mut context = None;
            // SAFETY: out-pointers to locals; the adapter the monitor is on.
            unsafe {
                D3D11CreateDevice(
                    &adapter,
                    D3D_DRIVER_TYPE_UNKNOWN,
                    HMODULE::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    None,
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    None,
                    Some(&mut context),
                )
            }
            .map_err(|e| Fault::lost(format!("no Direct3D 11 device: {e}")))?;
            let (Some(device), Some(context)) = (device, context) else {
                return Err(Fault::lost("no Direct3D 11 device"));
            };
            // Refused while another desktop is shown, on some hybrid
            // laptops, and past a few duplications at once.
            // SAFETY: a device on the output's own adapter.
            let duplication = unsafe { output.DuplicateOutput(&device) }
                .map_err(|e| Fault::lost(format!("duplication: {e}")))?;
            parts.push(Part {
                device,
                context,
                duplication,
                desktop,
                at: (0, 0),
                staging: None,
            });
        }
        let rects: Vec<Rect> = parts.iter().map(|p| p.desktop).collect();
        let (whole, at) = layout(&rects).map_err(Fault::Lost)?;
        for (part, at) in parts.iter_mut().zip(at) {
            part.at = at;
        }
        let canvas = blank(whole.width as u32, whole.height as u32).map_err(Fault::Lost)?;
        let mut capture = Capture {
            parts,
            canvas,
            shown: None,
            pointer: pointer.then(Pointer::default),
        };
        // Each monitor's first picture, so that none starts black.
        for i in 0..capture.parts.len() {
            let mut failed = None;
            let got = poll_until(FIRST, Duration::ZERO, || match capture.next(i, 100) {
                Ok(Some(_)) => Some(()),
                Ok(None) => None,
                Err(fault) => {
                    failed = Some(fault);
                    Some(())
                }
            });
            if let Some(fault) = failed {
                return Err(fault);
            }
            if got.is_none() {
                return Err(Fault::lost("no picture came"));
            }
        }
        Ok(capture)
    }

    /// Takes the next frame of part `i`, if one comes within `wait` ms:
    /// whether it changed the picture, or `None` where none came that has
    /// one (the pointer alone moved).
    fn next(&mut self, i: usize, wait: u32) -> Result<Option<bool>, Fault> {
        let Some(part) = self.parts.get_mut(i) else {
            return Ok(None);
        };
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource: Option<IDXGIResource> = None;
        // SAFETY: out-pointers to locals.
        match unsafe {
            part.duplication
                .AcquireNextFrame(wait, &mut info, &mut resource)
        } {
            Ok(()) => {}
            Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(None),
            Err(e) => return Err(Fault::lost(e)),
        }
        let held = Held(part.duplication.clone());
        // The pointer: where it is (only when it moved) and its shape (only
        // when that changed).
        if let Some(pointer) = &mut self.pointer {
            pointer.changed |= info.LastMouseUpdateTime != 0 || info.PointerShapeBufferSize > 0;
            if info.LastMouseUpdateTime != 0 {
                if info.PointerPosition.Visible.as_bool() {
                    let p = info.PointerPosition.Position;
                    pointer.at = (part.at.0.saturating_add(p.x), part.at.1.saturating_add(p.y));
                    pointer.on = Some(i);
                } else if pointer.on == Some(i) {
                    pointer.on = None;
                }
            }
            let size = info.PointerShapeBufferSize;
            if size > 0 && size <= MAX_SHAPE {
                pointer.shape.resize(size as usize, 0);
                let mut needed = 0u32;
                let mut shape = DXGI_OUTDUPL_POINTER_SHAPE_INFO::default();
                // SAFETY: the buffer holds `size` bytes, as said.
                let got = unsafe {
                    part.duplication.GetFramePointerShape(
                        size,
                        pointer.shape.as_mut_ptr() as *mut _,
                        &mut needed,
                        &mut shape,
                    )
                };
                pointer.kind = got.ok().and_then(|()| Shape::from_dxgi(shape.Type));
                pointer.width = shape.Width;
                pointer.height = shape.Height;
                pointer.pitch = shape.Pitch;
            }
        }
        let mut changed = None;
        if info.LastPresentTime != 0 || info.AccumulatedFrames > 0 {
            let resource = resource.ok_or_else(|| Fault::lost("a frame without a picture"))?;
            let texture: ID3D11Texture2D = resource.cast().map_err(Fault::lost)?;
            changed = Some(copy(part, &texture, &mut self.canvas)?);
        }
        drop(held);
        Ok(changed)
    }

    /// Looks again: whether the picture is another, or the pointer moved
    /// where it is shared. A frame may show what the last one showed (what
    /// was drawn is covered), and then it is not.
    pub fn look(&mut self) -> Result<bool, Fault> {
        let mut changed = false;
        for i in 0..self.parts.len() {
            // Every frame that is waiting, up to a few: the newest counts.
            for _ in 0..4 {
                let Some(other) = self.next(i, 0)? else {
                    break;
                };
                changed |= other;
            }
        }
        let Some(p) = &mut self.pointer else {
            return Ok(changed);
        };
        if !std::mem::take(&mut p.changed) && !changed && self.shown.is_some() {
            return Ok(false);
        }
        let shown = self.shown.get_or_insert_with(|| Picture {
            width: 0,
            height: 0,
            bgra: Vec::new(),
        });
        shown.width = self.canvas.width;
        shown.height = self.canvas.height;
        shown.bgra.clear();
        shown.bgra.extend_from_slice(&self.canvas.bgra);
        if p.on.is_some()
            && let Some(kind) = p.kind
        {
            draw_pointer(
                shown,
                kind,
                &p.shape,
                p.pitch as usize,
                p.width,
                p.height,
                p.at.0,
                p.at.1,
            );
        }
        Ok(true)
    }

    /// What was seen at the last look.
    pub fn picture(&self) -> &Picture {
        self.shown.as_ref().unwrap_or(&self.canvas)
    }

    pub fn last(self) -> Option<Picture> {
        Some(self.canvas)
    }
}

/// Copies the desktop's texture of `part` into its place in `canvas`:
/// whether that changed a pixel.
fn copy(part: &mut Part, texture: &ID3D11Texture2D, canvas: &mut Picture) -> Result<bool, Fault> {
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
    if (desc.Width as i32, desc.Height as i32) != (part.desktop.width, part.desktop.height) {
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
                part.device
                    .CreateTexture2D(&staging_desc, None, Some(&mut made))
            }
            .map_err(Fault::lost)?;
            let made = made.ok_or_else(|| Fault::lost("no staging texture"))?;
            part.staging = Some((made.clone(), desc.Width, desc.Height));
            made
        }
    };
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    // SAFETY: both textures are this device's and of one size and format;
    // the mapping is read only within its rows and let go of below.
    unsafe {
        part.context.CopyResource(&staging, texture);
        part.context
            .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
            .map_err(|e| Fault::lost(format!("map: {e}")))?;
    }
    let pitch = mapped.RowPitch as usize;
    let copied = if mapped.pData.is_null() {
        Err("an empty mapping".to_string())
    } else {
        // SAFETY: a mapped staging texture holds `RowPitch` bytes for each
        // of its rows.
        let src = unsafe {
            std::slice::from_raw_parts(mapped.pData as *const u8, pitch * desc.Height as usize)
        };
        copy_rows(
            src,
            pitch,
            desc.Width,
            desc.Height,
            canvas,
            part.at.0,
            part.at.1,
        )
    };
    // SAFETY: mapped just above.
    unsafe { part.context.Unmap(&staging, 0) };
    copied.map_err(Fault::Lost)
}
