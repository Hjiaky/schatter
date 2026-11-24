//! Reading this machine's screen from an X11 server.

use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ConnectionExt, ImageFormat, ImageOrder, VisualClass, Window};
use x11rb::rust_connection::RustConnection;

use crate::{MAX_DIMENSION, Picture};

/// The whole X11 screen (root window of the default screen of `$DISPLAY`).
///
/// Each grab is a plain `GetImage` request: the server sends the pixels over
/// its socket. (MIT-SHM, which would save that copy, is not used.) The screen
/// has to have the usual layout: a TrueColor visual of depth 24 or 32 with 32
/// bits per pixel stored as B G R X.
pub struct Capturer {
    connection: RustConnection,
    root: Window,
    width: u32,
    height: u32,
}

impl Capturer {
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
        };
        capturer.measure()?;
        Ok(capturer)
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
        self.width = width;
        self.height = height;
        Ok(())
    }

    /// The screen now. Alpha is forced to 255.
    pub fn grab(&mut self) -> Result<Picture, String> {
        self.measure()?;
        let image = self
            .connection
            .get_image(
                ImageFormat::Z_PIXMAP,
                self.root,
                0,
                0,
                self.width as u16,
                self.height as u16,
                !0,
            )
            .map_err(|e| format!("lost the X display: {e}"))?
            .reply()
            .map_err(|e| format!("cannot read the screen: {e}"))?;
        let mut bgra = image.data;
        if bgra.len() != self.width as usize * self.height as usize * 4 {
            return Err(format!(
                "the X server sent {} bytes for a screen of {}x{}",
                bgra.len(),
                self.width,
                self.height
            ));
        }
        for pixel in bgra.chunks_exact_mut(4) {
            pixel[3] = 255;
        }
        Ok(Picture {
            width: self.width,
            height: self.height,
            bgra,
        })
    }
}
