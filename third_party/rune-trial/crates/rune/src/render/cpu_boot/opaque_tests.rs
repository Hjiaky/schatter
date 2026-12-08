//! An opaque image drawn whole a row at a time (`raster::Opaque`) puts the same bytes into the
//! window as the pixel-by-pixel path: each scene is painted both ways and compared.

use std::sync::atomic::Ordering;

use super::raster::{SLOW_IMAGES, WHOLE_PIXELS};
use super::{CpuPainter, Scene, Target, paint};
use crate::pixels::{ImageAtlas, Pixels};
use crate::render::instance::shader_consts as sc;
use crate::render::{Instance, KIND_IMAGE, KIND_RECT, NO_CLIP};
use crate::text::Atlas;

/// A `w × h` straight-alpha image whose texels run through every byte value; `alpha` picks each
/// texel's alpha from its place.
fn picture(w: u32, h: u32, alpha: impl Fn(u32, u32) -> u8) -> Pixels {
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let n = y * w + x;
            rgba.extend_from_slice(&[(n * 7) as u8, (n * 13 + 50) as u8, (n * 29 + 100) as u8, alpha(x, y)]);
        }
    }
    let px = Pixels::new();
    px.set(w, h, rgba);
    px
}

fn image(rect: [f32; 4], uv: [u32; 4], page: usize, flags: u32, radii: [f32; 4], fill_a: f32, clip: [f32; 4]) -> Instance {
    Instance {
        rect,
        radii,
        fill: [1.0, 1.0, 1.0, fill_a],
        border: [0.0; 4],
        params: [page as f32, KIND_IMAGE, flags as f32, 1.0],
        uv: uv.map(|v| v as f32),
        clip,
        fade: [0; 4],
    }
}

fn rect(bounds: [f32; 4], fill: [f32; 4]) -> Instance {
    Instance { rect: bounds, radii: [0.0; 4], fill, border: [0.0; 4], params: [0.0, KIND_RECT, 0.0, 1.0], uv: [0.0; 4], clip: NO_CLIP, fade: [0; 4] }
}

/// Paints `instances` both ways, once from scratch and once over the frame before with a
/// retained painter, and says where the bytes differ.
fn both_ways(case: usize, instances: &[Instance], images: &ImageAtlas, size: (u32, u32)) -> Vec<u8> {
    let atlas = Atlas::new();
    let clear = [0.1, 0.12, 0.15, 1.0];
    let scene = Scene::new(instances, &atlas, images, size, clear).srgb_blend(true);
    let mut out = [vec![0u8; (size.0 * size.1 * 4) as usize], vec![0u8; (size.0 * size.1 * 4) as usize]];
    for (k, buf) in out.iter_mut().enumerate() {
        SLOW_IMAGES.store(k == 1, Ordering::Relaxed);
        paint(&scene, &mut Target::new(buf, size.0, size.1), 3).expect("paints");
    }
    SLOW_IMAGES.store(false, Ordering::Relaxed);
    if let Some(at) = out[0].iter().zip(&out[1]).position(|(a, b)| a != b) {
        let px = at / 4;
        panic!("case {case}: pixel ({}, {}) differs: {:?} drawn whole, {:?} pixel by pixel", px as u32 % size.0, px as u32 / size.0, &out[0][px * 4..px * 4 + 4], &out[1][px * 4..px * 4 + 4]);
    }
    // The retained painter, repainting only what changed, also agrees.
    let mut kept = [vec![0u8; (size.0 * size.1 * 4) as usize], vec![0u8; (size.0 * size.1 * 4) as usize]];
    for (k, buf) in kept.iter_mut().enumerate() {
        SLOW_IMAGES.store(k == 1, Ordering::Relaxed);
        let mut painter = CpuPainter::new(2);
        painter.paint(&scene, &mut Target::new(buf, size.0, size.1)).expect("paints");
    }
    SLOW_IMAGES.store(false, Ordering::Relaxed);
    assert!(kept[0] == kept[1] && kept[0] == out[0], "case {case}: the retained painter differs");
    out.into_iter().next().unwrap_or_default()
}

#[test]
fn an_opaque_image_drawn_whole_is_the_same_as_pixel_by_pixel() {
    let mut images = ImageAtlas::default();
    let opaque = picture(97, 61, |_, _| 255);
    let mixed = picture(40, 30, |x, y| match (x + 3 * y) % 5 { 0 => 0, 1 => 128, 2 => 254, _ => 255 });
    let big = picture(1100, 70, |_, _| 255);
    let p = images.place(&opaque, [97.0, 61.0]).expect("places");
    let m = images.place(&mixed, [40.0, 30.0]).expect("places");
    let b = images.place(&big, [1100.0, 70.0]).expect("places");
    let near = sc::IMAGE_FLAG_NEAREST;
    let pm = sc::IMAGE_FLAG_PREMULTIPLIED;
    let cases: Vec<Vec<Instance>> = vec![
        // Pixel for pixel at a whole origin, square and rounded, continuous corners.
        vec![image([10.0, 7.0, 97.0, 61.0], p.rect, p.page, near, [0.0; 4], 1.0, NO_CLIP)],
        vec![image([10.0, 7.0, 97.0, 61.0], p.rect, p.page, near, [8.0, 3.0, 0.0, 12.0], 1.0, NO_CLIP)],
        vec![image([10.0, 7.0, 97.0, 61.0], p.rect, p.page, near, [-10.0; 4], 1.0, NO_CLIP)],
        // Off the pixel grid, scaled up and down, cropped by a clip rect.
        vec![image([10.3, 7.6, 97.0, 61.0], p.rect, p.page, near, [4.0; 4], 1.0, NO_CLIP)],
        vec![image([3.0, 2.0, 194.0, 122.0], p.rect, p.page, near, [0.0; 4], 1.0, NO_CLIP)],
        vec![image([3.5, 2.25, 67.9, 42.7], p.rect, p.page, near, [2.0; 4], 1.0, NO_CLIP)],
        vec![image([10.0, 7.0, 97.0, 61.0], p.rect, p.page, near, [0.0; 4], 1.0, [30.5, 20.25, 80.0, 50.0])],
        // A crop of the image, premultiplied, behind an opaque box and under a translucent one.
        vec![
            image([20.0, 10.0, 60.0, 40.0], [p.rect[0] + 11, p.rect[1] + 5, 60, 40], p.page, near | pm, [0.0; 4], 1.0, NO_CLIP),
            rect([30.0, 20.0, 20.0, 10.0], [0.2, 0.3, 0.4, 1.0]),
            rect([45.0, 15.0, 30.0, 30.0], [0.1, 0.0, 0.2, 0.5]),
        ],
        // Texels that aren't opaque, and what the fast path doesn't take: bilinear, a tint, a
        // translucent fill.
        vec![image([5.0, 5.0, 80.0, 60.0], m.rect, m.page, near, [3.0; 4], 1.0, NO_CLIP)],
        vec![image([5.0, 5.0, 97.0, 61.0], p.rect, p.page, 0, [0.0; 4], 1.0, NO_CLIP)],
        vec![image([5.0, 5.0, 97.0, 61.0], p.rect, p.page, near | sc::IMAGE_FLAG_TINT, [0.0; 4], 1.0, NO_CLIP)],
        vec![image([5.0, 5.0, 97.0, 61.0], p.rect, p.page, near, [0.0; 4], 0.5, NO_CLIP)],
        // Across many tiles, past the window's edges.
        vec![image([-17.0, 9.0, 1100.0, 70.0], b.rect, b.page, near, [6.0; 4], 1.0, NO_CLIP)],
        // Degenerate: a sub-texel crop, a box too small for its corners.
        vec![image([8.0, 8.0, 16.0, 16.0], [p.rect[0] + 1, p.rect[1], 0, 0], p.page, near, [0.0; 4], 1.0, NO_CLIP)],
        vec![image([8.0, 8.0, 5.0, 5.0], p.rect, p.page, near, [9.0; 4], 1.0, NO_CLIP)],
    ];
    let before = WHOLE_PIXELS.load(Ordering::Relaxed);
    let copied: Vec<Vec<u8>> = cases.iter().enumerate().map(|(n, instances)| both_ways(n, instances, &images, (210, 130))).collect();
    // The same pictures drawn from their own buffers (`ImageAtlas::draw_in_place`).
    let mut moved = ImageAtlas::default();
    moved.draw_in_place(true);
    let places = [moved.place(&opaque, [97.0, 61.0]), moved.place(&mixed, [40.0, 30.0]), moved.place(&big, [1100.0, 70.0])];
    assert!(places.iter().all(|q| q.is_some_and(|q| moved.regions(q.page).any(|r| r.data.is_some()))), "drawn in place");
    assert_eq!(places.map(|q| q.map(|q| (q.page, q.rect))), [Some((p.page, p.rect)), Some((m.page, m.rect)), Some((b.page, b.rect))], "placed where the copies were");
    for (n, instances) in cases.iter().enumerate() {
        assert!(both_ways(100 + n, instances, &moved, (210, 130)) == copied[n], "case {n}: drawn in place, the bytes differ from the copy's");
    }
    // The cases took the row path (other tests may add to the count, never take from it).
    assert!(WHOLE_PIXELS.load(Ordering::Relaxed) - before > 50_000, "the opaque images were drawn pixel by pixel");
}

#[test]
fn every_opaque_byte_comes_out_as_the_blend_puts_it() {
    // One row of 256 opaque texels, each channel every value, drawn whole and pixel by pixel.
    let mut rgba = Vec::with_capacity(256 * 4);
    for v in 0..=255u8 { rgba.extend_from_slice(&[v, 255 - v, v.wrapping_mul(3), 255]); }
    let px = Pixels::new();
    px.set(256, 1, rgba);
    let mut images = ImageAtlas::default();
    let p = images.place(&px, [256.0, 1.0]).expect("places");
    let stretched = image([0.0, 0.0, 256.0, 9.0], p.rect, p.page, sc::IMAGE_FLAG_NEAREST, [0.0; 4], 1.0, NO_CLIP);
    let _ = both_ways(0, &[stretched], &images, (260, 10));
}
