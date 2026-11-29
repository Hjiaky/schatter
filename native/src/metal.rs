//! Liquid metal, where the theme of that name has it (`ui/material.rs`
//! marks the places): Rune hands every frame to [`Metal`], which draws it
//! as Rune would and, in each marked place, a layer of `rune-fx`'s liquid
//! metal.
//!
//! What it costs is held down here. A frame without a marked place is
//! Rune's own frame, and the window rests as before. With marked places
//! the metal flows, so the window draws on, but only while it is the one
//! in front and the system does not ask for less motion: else the metal
//! stands as it was and the window rests. There are never more than
//! [`MAX_LAYERS`] layers, however many places are marked.

use rune::compose::{Compositor, DeviceKey, Frame};
use rune::render::{EffectPhase, EffectSite, KIND_EFFECT};
use rune_fx::{Fx, FxFrame, FxLayer, FxOptions, FxRenderer, FxSlot, LiquidMetalParams, Shape, rgb};

use crate::ui::Client;
use crate::ui::material::METAL_MARK;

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

/// The layer for one marked place: what `material::metal` wrote into it,
/// read with care (it is this program's own, but a number is a number).
fn layer(data: [f32; 4], shape: Shape, t: f32, still: bool) -> FxLayer {
    let width = if data[1].is_finite() {
        data[1].clamp(0.5, 8.0)
    } else {
        1.5
    };
    let fx = if data[0] >= 0.5 {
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

/// Draws the window, and the metal in it.
#[derive(Default)]
pub struct Metal {
    drawn: Option<Drawn>,
    /// The metal's own clock, in seconds: it runs only while it flows, so
    /// that it goes on where it stopped.
    t: f32,
    /// Whether the last frame had metal that flows.
    flowing: bool,
    /// Whether the last frame had metal at all.
    any: bool,
}

impl Compositor<Client> for Metal {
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
        let rests = f.rt.state.metal_rests();
        let calm = f.rt.state.metal_calm();
        if !rests && f.dt.is_finite() {
            // A frame after a long rest is not a long step.
            self.t = (self.t + (f.dt as f32).clamp(0.0, 0.1)) % 3600.0;
        }
        let mut at: Vec<u32> = Vec::new();
        let mut layers: Vec<FxLayer> = Vec::new();
        let mut slots: Vec<FxSlot> = Vec::new();
        for (n, i) in f.rt.instances.iter().enumerate() {
            if layers.len() >= MAX_LAYERS {
                break;
            }
            if i.params[1] != KIND_EFFECT || f.rt.marks.get(n).copied() != Some(METAL_MARK) {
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
            layers.push(layer(i.uv, Shape::rounded(x, y, w, h, r), self.t, calm));
            slots.push(FxSlot::default().scale(k).clip(i.clip, i.fade));
        }
        self.any = !layers.is_empty();
        self.flowing = self.any && !rests;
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
                if let EffectPhase::Draw(pass) = phase {
                    fx.draw_layer_in(pass, site.format, site.origin, k);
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
        ] {
            let _ = layer(data, shape(), 0.0, false);
            let _ = layer(data, shape(), f32::MAX, true);
        }
    }
}
