//! What two themes are made of that Rune does not draw by itself
//! (`ui/material.rs` marks the places): liquid metal, and the lenses of
//! clear glass. Rune hands every frame to [`Effects`], which draws it as
//! Rune would and, in each marked place, a layer of `rune-fx`.
//!
//! What it costs is held down here. A frame without a marked place is
//! Rune's own frame, and the window rests as before. A lens stands still:
//! it is drawn when the window is, and asks for no frame. Metal flows, so
//! with it the window draws on, but only while it is the one in front and
//! the system does not ask for less motion: else the metal stands as it
//! was and the window rests. There are never more than [`MAX_LAYERS`]
//! layers, however many places are marked.

use rune::compose::{Compositor, DeviceKey, Frame};
use rune::render::{EffectPhase, EffectSite, KIND_EFFECT};
use rune_fx::{
    Fx, FxFrame, FxLayer, FxOptions, FxRenderer, FxSlot, LensParams, LiquidMetalParams, Shape, rgb,
};

use crate::ui::Client;
use crate::ui::material::{KIND_LENS, KIND_RIM, MARK};

/// The most layers of metal in one frame; places past them stay as the
/// theme's colours leave them.
pub const MAX_LAYERS: usize = 48;

/// The rail: a slab of dark steel that moves like oil, slowly, with wide
/// waves, so that what stands on it stays the thing to look at.
fn slab() -> LiquidMetalParams {
    LiquidMetalParams {
        tint: rgb(0x596069),
        light: rgb(0xd6deec),
        flow: 0.42,
        scale: 280.0,
        speed: 0.08,
        bevel: 0.0,
        dome: 0.2,
        angle: -0.3,
        iridescence: 0.1,
        contrast: 1.1,
        ..LiquidMetalParams::gunmetal()
    }
}

/// A rim: polished chrome running round an edge.
fn rim() -> LiquidMetalParams {
    LiquidMetalParams {
        scale: 90.0,
        speed: 0.14,
        flow: 0.45,
        iridescence: 0.16,
        // Its shadows stay silver: a rim is a line, and a line with
        // black in it is a broken one.
        contrast: 0.7,
        ..LiquidMetalParams::chrome()
    }
}

/// A lens of clear glass, for something `least` points across at its
/// narrowest: it bends what is under it along its edge, splits the light
/// a little there, and has light on its rim. Its middle is flat; that
/// writing on it reads over writing under it is seen to by what it lies
/// on (`material::pane`: a little blur, a little smoke).
fn lens(small: bool, least: f32) -> LensParams {
    // The bent edge never takes more than a third of the thing.
    let most = if least.is_finite() {
        (least / 3.0).max(1.0)
    } else {
        1.0
    };
    let (bevel, depth) = if small { (5.0, 6.0) } else { (11.0, 13.0) };
    LensParams {
        bevel: f32::min(bevel, most),
        depth: f32::min(depth, most),
        dispersion: 0.12,
        magnification: 1.0,
        // What is under it is softened by Rune before the lens sees it
        // (`material::pane`).
        frost: 0.0,
        shadow: 0.0,
        rim: 1.5,
        tint: rgb(0x1a2444),
        veil: 0.1,
        ..LensParams::default()
    }
}

/// The layer for one marked place: what `ui/material.rs` wrote into it,
/// read with care (it is this program's own, but a number is a number).
/// `least`: the place's narrower side, in points.
fn layer(data: [f32; 4], shape: Shape, least: f32, t: f32, still: bool) -> FxLayer {
    let fx = if data[0] == KIND_LENS {
        Fx::lens(lens(data[1] >= 0.5, least))
    } else if data[0] == KIND_RIM {
        let width = if data[1].is_finite() {
            data[1].clamp(0.5, 8.0)
        } else {
            1.5
        };
        Fx::fill(rim().border(width))
    } else {
        Fx::fill(slab())
    };
    fx.on(shape).at(t).reduced(still)
}

struct Drawn {
    device: DeviceKey,
    format: wgpu::TextureFormat,
    fx: FxRenderer,
}

/// Draws the window, and the metal and the lenses in it.
#[derive(Default)]
pub struct Effects {
    drawn: Option<Drawn>,
    /// The metal's own clock, in seconds: it runs only while it flows, so
    /// that it goes on where it stopped.
    t: f32,
    /// Whether the last frame had something that moves by itself.
    flowing: bool,
    /// Whether the last frame had a marked place at all.
    any: bool,
}

impl Compositor<Client> for Effects {
    fn animating(&self) -> bool {
        self.flowing
    }

    fn draws_own(&self) -> bool {
        self.any
    }

    fn release_gpu(&mut self) {
        self.drawn = None;
    }

    fn render(&mut self, f: &mut Frame<'_, Client>) {
        // Whether the window was made to be seen through, and is.
        f.rt.state.surface_is(f.rt.transparent);
        let rests = f.rt.state.effects_rest();
        let calm = f.rt.state.effects_calm();
        if !rests && f.dt.is_finite() {
            // A frame after a long rest is not a long step.
            self.t = (self.t + (f.dt as f32).clamp(0.0, 0.1)) % 3600.0;
        }
        let mut at: Vec<u32> = Vec::new();
        let mut lens: Vec<bool> = Vec::new();
        let mut layers: Vec<FxLayer> = Vec::new();
        let mut slots: Vec<FxSlot> = Vec::new();
        for (n, i) in f.rt.instances.iter().enumerate() {
            if layers.len() >= MAX_LAYERS {
                break;
            }
            if i.params[1] != KIND_EFFECT || f.rt.marks.get(n).copied() != Some(MARK) {
                continue;
            }
            let k = i.params[3];
            if !k.is_finite() || k <= 0.0 {
                continue;
            }
            let [x, y, w, h] = i.rect.map(|v| v / k);
            if !(w > 0.0 && h > 0.0) {
                continue;
            }
            let r = i.radii.iter().fold(0.0f32, |a, v| a.max(v.abs())) / k;
            at.push(n as u32);
            lens.push(i.uv[0] == KIND_LENS);
            layers.push(layer(
                i.uv,
                Shape::rounded(x, y, w, h, r),
                w.min(h),
                self.t,
                calm,
            ));
            slots.push(FxSlot::default().scale(k).clip(i.clip, i.fade));
        }
        self.any = !layers.is_empty();
        self.flowing = !rests && layers.iter().any(FxLayer::is_animating);
        if !self.any {
            // Another theme: nothing of this is kept.
            self.drawn = None;
            f.draw_ui();
            return;
        }
        let (device, queue, size) = (f.device, f.queue, f.size);
        let key = f.device_key();
        if self
            .drawn
            .as_ref()
            .is_none_or(|d| d.device != key || d.format != f.format)
        {
            self.drawn = None;
            let mut fx = FxRenderer::new(device, f.format, FxOptions { dither: true });
            // What a part drawn as one layer is drawn into (a fading dialog).
            fx.add_format(device, wgpu::TextureFormat::Rgba16Float);
            self.drawn = Some(Drawn {
                device: key,
                format: f.format,
                fx,
            });
        }
        let Some(drawn) = self.drawn.as_mut() else {
            f.draw_ui();
            return;
        };
        let fx = &mut drawn.fx;
        fx.set_srgb_blend(f.srgb_blend());
        fx.prepare_with_slots(
            device,
            queue,
            &FxFrame {
                viewport: [size.0, size.1],
                scale: 1.0,
                layers: &layers,
                backdrop: None,
                sources: &[],
            },
            &slots,
        );
        let clear = f.rt.clear_color();
        f.ui.set_fade_stops(f.rt.fade_stops());
        f.ui.prepare(device, queue, &mut f.rt.text.atlas, &f.rt.instances, size);
        f.ui.draw_with_backdrop(
            f.encoder,
            f.target,
            clear,
            &mut |phase, site: &EffectSite<'_>| {
                let Some(k) = at.iter().position(|n| *n == site.index) else {
                    return;
                };
                // A part drawn as one layer (a float while it fades in)
                // has under it only what that layer holds: a lens there
                // would bend nothing, and be dark. It waits; the float
                // has its blur and its smoke meanwhile.
                if site.in_layer && lens[k] {
                    return;
                }
                match phase {
                    // What a lens bends: the window as far as it is drawn.
                    EffectPhase::Backdrop(encoder) => {
                        if let Some(under) = site.backdrop {
                            fx.blur_backdrop(device, queue, encoder, under, k);
                        }
                    }
                    EffectPhase::Draw(pass) => {
                        fx.draw_layer_in(pass, site.format, site.origin, k);
                    }
                }
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_marked_place_is_read_with_care() {
        let shape = || Shape::rounded(0.0, 0.0, 64.0, 800.0, 0.0);
        for data in [
            [0.0; 4],
            [1.0, 1.5, 0.0, 0.0],
            [f32::NAN; 4],
            [f32::INFINITY, f32::NEG_INFINITY, 0.0, 0.0],
            [1.0, 1e30, 0.0, 0.0],
            [-5.0, -5.0, 0.0, 0.0],
            [KIND_LENS, 0.0, 0.0, 0.0],
            [KIND_LENS, f32::NAN, 0.0, 0.0],
        ] {
            let _ = layer(data, shape(), 64.0, 0.0, false);
            let _ = layer(data, shape(), f32::NAN, f32::MAX, true);
        }
        // A lens on something small bends no more of it than a third,
        // and on nonsense next to nothing.
        assert!(lens(false, 12.0).bevel <= 4.0);
        assert!(lens(true, 0.0).bevel <= 1.0);
        assert!(lens(false, f32::NAN).depth <= 1.0);
    }
}
