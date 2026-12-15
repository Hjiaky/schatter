//! The screen as the graphics card hands it over (DXGI's Desktop
//! Duplication): each monitor's picture comes out of the compositor
//! already made, only when it changed, without the screen being drawn
//! again for the reader as GDI does it. One [`Duplication`] holds every
//! monitor there is and cuts the part asked for out of them.
//!
//! Never run by its author: written against the Windows API and checked by
//! the compiler only (see `native/RELEASE.md`). Whatever it cannot do, it
//! says by `None`, and the caller reads the screen with GDI as before.

use std::time::{Duration, Instant};

use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_FLAG, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
    D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING, D3D11CreateDevice, ID3D11Device,
    ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_MODE_ROTATION_IDENTITY, DXGI_MODE_ROTATION_UNSPECIFIED,
    DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO,
    IDXGIAdapter1, IDXGIFactory1, IDXGIOutput1, IDXGIOutputDuplication, IDXGIResource,
};
use windows::core::Interface;

use crate::MAX_DIMENSION;

/// Monitors read at most; what is behind them is not looked at.
const MAX_OUTPUTS: usize = 16;

/// How long the first picture of a monitor is waited for. Later ones are
/// taken if they are there and not waited for.
const FIRST_PICTURE: Duration = Duration::from_millis(500);

/// How often the monitors are asked for again after they were taken away
/// (a change of resolution, the secure desktop, a locked screen).
const AGAIN_EVERY: Duration = Duration::from_millis(500);

/// One monitor: where it stands, and its newest picture.
struct Output {
    /// On the virtual screen: x, y, width, height.
    rect: (i32, i32, i32, i32),
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    duplication: IDXGIOutputDuplication,
    /// A texture the processor can read, of the monitor's size.
    staging: Option<ID3D11Texture2D>,
    /// B G R A, `rect.2 * rect.3 * 4` bytes; all zero until the first
    /// picture came.
    pixels: Vec<u8>,
    seen: bool,
}

/// What became of asking a monitor for its newest picture.
enum Asked {
    /// There was one, or none since the last: `pixels` is what is shown.
    Fine,
    /// The monitor was taken away: everything is to be set up again.
    Lost,
    /// Something this does not know how to go on from.
    Failed,
}

impl Output {
    fn ask(&mut self) -> Asked {
        let wait = if self.seen {
            0
        } else {
            FIRST_PICTURE.as_millis() as u32
        };
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource: Option<IDXGIResource> = None;
        // SAFETY: both are written by the call or left as they are.
        let acquired = unsafe {
            self.duplication
                .AcquireNextFrame(wait, &mut info, &mut resource)
        };
        match acquired {
            Ok(()) => {}
            Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Asked::Fine,
            Err(e) if e.code() == DXGI_ERROR_ACCESS_LOST => return Asked::Lost,
            Err(_) => return Asked::Failed,
        }
        // A frame in which only the pointer moved has no new picture.
        let copied = if info.LastPresentTime != 0 || !self.seen {
            resource.is_some_and(|resource| self.copy(&resource))
        } else {
            true
        };
        // SAFETY: the frame acquired above is given back once.
        let released = unsafe { self.duplication.ReleaseFrame() };
        match (copied, released) {
            (true, Ok(())) => Asked::Fine,
            (_, Err(e)) if e.code() == DXGI_ERROR_ACCESS_LOST => Asked::Lost,
            // Another size or layout than the monitor had: set up again.
            (false, _) => Asked::Lost,
            (_, Err(_)) => Asked::Failed,
        }
    }

    /// The frame's texture into `pixels`, by way of a texture the processor
    /// can read. `false` when it is not the monitor's size or not B G R A.
    fn copy(&mut self, resource: &IDXGIResource) -> bool {
        let Ok(texture) = resource.cast::<ID3D11Texture2D>() else {
            return false;
        };
        let (w, h) = (self.rect.2 as usize, self.rect.3 as usize);
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: a live texture and a structure of its own kind.
        unsafe { texture.GetDesc(&mut desc) };
        if desc.Width as usize != w
            || desc.Height as usize != h
            || desc.Format != DXGI_FORMAT_B8G8R8A8_UNORM
        {
            return false;
        }
        if self.staging.is_none() {
            let wanted = D3D11_TEXTURE2D_DESC {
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
            let mut made: Option<ID3D11Texture2D> = None;
            // SAFETY: the description is whole; the texture is written to
            // `made` or the call fails.
            let created = unsafe { self.device.CreateTexture2D(&wanted, None, Some(&mut made)) };
            if created.is_err() || made.is_none() {
                return false;
            }
            self.staging = made;
        }
        let Some(staging) = &self.staging else {
            return false;
        };
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: both textures are this device's and of one size and
        // layout; the mapping is read within its rows and let go below.
        unsafe {
            self.context.CopyResource(staging, &texture);
            if self
                .context
                .Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .is_err()
            {
                return false;
            }
            let pitch = mapped.RowPitch as usize;
            let fits = !mapped.pData.is_null() && pitch >= w * 4 && self.pixels.len() == w * h * 4;
            if fits {
                let from = mapped.pData.cast::<u8>();
                for (row, out) in self.pixels.chunks_exact_mut(w * 4).enumerate() {
                    std::ptr::copy_nonoverlapping(from.add(row * pitch), out.as_mut_ptr(), w * 4);
                }
            }
            self.context.Unmap(staging, 0);
            if !fits {
                return false;
            }
        }
        self.seen = true;
        true
    }
}

/// Every monitor, duplicated.
pub struct Duplication {
    outputs: Vec<Output>,
    /// Set while the monitors are taken away, with when they were asked
    /// for last.
    lost: Option<Instant>,
}

impl Duplication {
    /// `None` where the desktop cannot be duplicated: no graphics card that
    /// does it, a session without a desktop, a monitor that is turned (its
    /// picture would have to be turned back, which this does not do), or
    /// one too large.
    pub fn new() -> Option<Self> {
        let outputs = outputs()?;
        Some(Self {
            outputs,
            lost: None,
        })
    }

    /// The smallest rectangle around all monitors: x, y, width, height.
    pub fn bounds(&self) -> (i32, i32, i32, i32) {
        let left = self.outputs.iter().map(|o| o.rect.0).min().unwrap_or(0);
        let top = self.outputs.iter().map(|o| o.rect.1).min().unwrap_or(0);
        let right = self.outputs.iter().map(|o| o.rect.0 + o.rect.2).max();
        let bottom = self.outputs.iter().map(|o| o.rect.1 + o.rect.3).max();
        (
            left,
            top,
            right.unwrap_or(0) - left,
            bottom.unwrap_or(0) - top,
        )
    }

    /// The part `region` (x, y, width, height on the virtual screen) of
    /// what the monitors show now, B G R A; black where no monitor is.
    /// `None` only before any monitor had a picture: from then on, while
    /// the monitors are taken away, it is the last picture there was.
    pub fn grab(&mut self, region: (i32, i32, i32, i32)) -> Option<Vec<u8>> {
        if let Some(at) = self.lost
            && at.elapsed() >= AGAIN_EVERY
        {
            match outputs() {
                Some(mut outputs) => {
                    // What a monitor showed stays until it shows anew.
                    for new in &mut outputs {
                        if let Some(old) = self.outputs.iter().find(|o| o.rect == new.rect) {
                            new.pixels.clone_from(&old.pixels);
                        }
                    }
                    self.outputs = outputs;
                    self.lost = None;
                }
                None => self.lost = Some(Instant::now()),
            }
        }
        if self.lost.is_none() {
            for output in &mut self.outputs {
                match output.ask() {
                    Asked::Fine => {}
                    Asked::Lost => {
                        // At once, the first time.
                        self.lost = Some(Instant::now() - AGAIN_EVERY);
                        break;
                    }
                    Asked::Failed => {
                        if !output.seen {
                            return None;
                        }
                        self.lost = Some(Instant::now());
                        break;
                    }
                }
            }
        }
        if !self.outputs.iter().any(|o| o.seen) {
            return None;
        }
        let (x, y, w, h) = region;
        if w <= 0 || h <= 0 || w as u32 > MAX_DIMENSION || h as u32 > MAX_DIMENSION {
            return None;
        }
        let mut bgra = vec![0u8; w as usize * h as usize * 4];
        for output in &self.outputs {
            let (ox, oy, ow, oh) = output.rect;
            // What of the region lies on this monitor.
            let (x0, y0) = (x.max(ox), y.max(oy));
            let (x1, y1) = ((x + w).min(ox + ow), (y + h).min(oy + oh));
            if x1 <= x0 || y1 <= y0 {
                continue;
            }
            let len = (x1 - x0) as usize * 4;
            for row in y0..y1 {
                let from = ((row - oy) as usize * ow as usize + (x0 - ox) as usize) * 4;
                let to = ((row - y) as usize * w as usize + (x0 - x) as usize) * 4;
                if let (Some(src), Some(dst)) = (
                    output.pixels.get(from..from + len),
                    bgra.get_mut(to..to + len),
                ) {
                    dst.copy_from_slice(src);
                }
            }
        }
        Some(bgra)
    }
}

/// Every monitor that is part of the desktop, each with a duplication of
/// its own; `None` if there is none or one of them cannot be duplicated.
fn outputs() -> Option<Vec<Output>> {
    let mut found = Vec::new();
    // SAFETY: plain COM calls; every interface is owned by its wrapper and
    // every structure is written by the call that is handed it.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        for a in 0.. {
            let Ok(adapter): Result<IDXGIAdapter1, _> = factory.EnumAdapters1(a) else {
                break;
            };
            // One device per graphics card, made when it has a monitor.
            let mut device: Option<(ID3D11Device, ID3D11DeviceContext)> = None;
            for o in 0.. {
                let Ok(output) = adapter.EnumOutputs(o) else {
                    break;
                };
                let desc = output.GetDesc().ok()?;
                if !desc.AttachedToDesktop.as_bool() {
                    continue;
                }
                if found.len() >= MAX_OUTPUTS {
                    return None;
                }
                if desc.Rotation != DXGI_MODE_ROTATION_IDENTITY
                    && desc.Rotation != DXGI_MODE_ROTATION_UNSPECIFIED
                {
                    return None;
                }
                let r = desc.DesktopCoordinates;
                let (w, h) = (r.right - r.left, r.bottom - r.top);
                if w <= 0 || h <= 0 || w as u32 > MAX_DIMENSION || h as u32 > MAX_DIMENSION {
                    return None;
                }
                if device.is_none() {
                    let (mut made, mut context) = (None, None);
                    D3D11CreateDevice(
                        &adapter,
                        D3D_DRIVER_TYPE_UNKNOWN,
                        HMODULE::default(),
                        D3D11_CREATE_DEVICE_FLAG(0),
                        None,
                        D3D11_SDK_VERSION,
                        Some(&mut made),
                        None,
                        Some(&mut context),
                    )
                    .ok()?;
                    device = Some((made?, context?));
                }
                let (device, context) = device.clone()?;
                let duplication = output
                    .cast::<IDXGIOutput1>()
                    .ok()?
                    .DuplicateOutput(&device)
                    .ok()?;
                found.push(Output {
                    rect: (r.left, r.top, w, h),
                    device,
                    context,
                    duplication,
                    staging: None,
                    pixels: vec![0; w as usize * h as usize * 4],
                    seen: false,
                });
            }
        }
    }
    (!found.is_empty()).then_some(found)
}
