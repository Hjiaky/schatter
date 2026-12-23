//! A picture whose rows change in part repaints only the tiles over those rows
//! (`damage::rows`), and never leaves one stale: a retained painter fed frame after frame is
//! compared with a painting from scratch of each.

use super::{CpuPainter, Scene, Target, paint};
use crate::pixels::{ImageAtlas, Pixels};
use crate::render::instance::shader_consts as sc;
use crate::render::{Instance, KIND_IMAGE, NO_CLIP};
use crate::text::Atlas;

/// A small generator, so the frames are the same at every run.
struct Dice(u64);

impl Dice {
    fn next(&mut self, below: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % u64::from(below)) as u32
    }
}

fn image(rect: [f32; 4], uv: [u32; 4], page: usize, flags: u32, wrap: f32) -> Instance {
    Instance {
        rect,
        radii: [5.0; 4],
        fill: [1.0; 4],
        border: rect,
        params: [page as f32, KIND_IMAGE, flags as f32, wrap],
        uv: uv.map(|v| v as f32),
        clip: NO_CLIP,
        fade: [0; 4],
    }
}

#[test]
fn a_picture_that_changes_in_rows_never_leaves_a_stale_one() {
    let (w, h) = (120u32, 90u32);
    let size = (300u32, 260u32);
    let mut rgba: Vec<u8> = (0..w * h * 4).map(|n| if n % 4 == 3 { 255 } else { (n * 31 % 251) as u8 }).collect();
    let pixels = Pixels::new();
    pixels.set(w, h, rgba.clone());
    let mut images = ImageAtlas::default();
    let atlas = Atlas::new();
    let clear = [0.2, 0.2, 0.25, 1.0];
    let mut painter = CpuPainter::new(3);
    let mut kept = vec![0u8; (size.0 * size.1 * 4) as usize];
    let mut dice = Dice(0x9e37_79b9_7f4a_7c15);
    let (mut repainted, mut painted) = (0, 0);
    for frame in 0..60 {
        // Some rows change, in a run or alone, the first and last among them; now and then a
        // frame is placed and not painted, as when the window had no buffer for it.
        let changes = dice.next(4);
        for _ in 0..changes {
            let y0 = match dice.next(5) { 0 => 0, 1 => h - 1, _ => dice.next(h) };
            let rows = 1 + dice.next(6);
            for y in y0..(y0 + rows).min(h) {
                let x = dice.next(w);
                let at = ((y * w + x) * 4) as usize;
                rgba[at] = rgba[at].wrapping_add(1 + dice.next(200) as u8);
                if dice.next(3) == 0 { rgba[at + 3] = dice.next(256) as u8; }
            }
        }
        pixels.set(w, h, rgba.clone());
        let p = images.place(&pixels, [w as f32, h as f32]).expect("places");
        let skip = dice.next(7) == 0;
        if skip { images.end_frame(); continue; }
        // The same picture drawn four ways: pixel for pixel, nearest and twice as large,
        // bilinear and smaller off the grid, and repeated past its edges.
        let instances = [
            image([4.0, 4.0, w as f32, h as f32], p.rect, p.page, sc::IMAGE_FLAG_NEAREST, 1.0),
            image([130.0, 2.0, 2.0 * w as f32, 2.0 * h as f32], p.rect, p.page, sc::IMAGE_FLAG_NEAREST, 1.0),
            image([10.3, 120.6, 87.5, 61.25], p.rect, p.page, 0, 1.0),
            Instance { border: [140.0, 180.0, 50.0, 40.0], ..image([120.0, 190.0, 170.0, 64.0], p.rect, p.page, 0, sc::IMAGE_WRAP_REPEAT as f32) },
        ];
        let scene = Scene::new(&instances, &atlas, &images, size, clear).srgb_blend(true);
        let p = painter.paint(&scene, &mut Target::new(&mut kept, size.0, size.1)).expect("paints");
        if frame > 0 { repainted += p.dirty_tiles; painted += p.tiles; }
        let mut fresh = vec![0u8; kept.len()];
        paint(&scene, &mut Target::new(&mut fresh, size.0, size.1), 2).expect("paints");
        if let Some(at) = kept.iter().zip(&fresh).position(|(a, b)| a != b) {
            let px = at as u32 / 4;
            panic!("frame {frame}: pixel ({}, {}) is stale", px % size.0, px / size.0);
        }
        images.end_frame();
    }
    // A few rows a frame: most tiles stayed.
    assert!(repainted * 2 < painted, "{repainted} of {painted} tiles repainted");
    // One texel of row 40 changes. In tiles of 64 × 32: the tile row over pixel row 44 in the
    // first drawing (2 tiles), over 82 in the doubled one (3), over 148 in the bilinear one (2),
    // and the whole of the repeated one (3 rows of 4): 19 of 45.
    let at = ((40 * w + 7) * 4) as usize;
    rgba[at] = rgba[at].wrapping_add(99);
    pixels.set(w, h, rgba);
    let p = images.place(&pixels, [w as f32, h as f32]).expect("places");
    let instances = [
        image([4.0, 4.0, w as f32, h as f32], p.rect, p.page, sc::IMAGE_FLAG_NEAREST, 1.0),
        image([130.0, 2.0, 2.0 * w as f32, 2.0 * h as f32], p.rect, p.page, sc::IMAGE_FLAG_NEAREST, 1.0),
        image([10.3, 120.6, 87.5, 61.25], p.rect, p.page, 0, 1.0),
        Instance { border: [140.0, 180.0, 50.0, 40.0], ..image([120.0, 190.0, 170.0, 64.0], p.rect, p.page, 0, sc::IMAGE_WRAP_REPEAT as f32) },
    ];
    let scene = Scene::new(&instances, &atlas, &images, size, clear).srgb_blend(true);
    let painted = painter.paint(&scene, &mut Target::new(&mut kept, size.0, size.1)).expect("paints");
    let mut fresh = vec![0u8; kept.len()];
    paint(&scene, &mut Target::new(&mut fresh, size.0, size.1), 2).expect("paints");
    assert!(kept == fresh, "one row: a stale pixel");
    assert_eq!(painted.dirty_tiles, 19, "one row changed: tiles repainted of {}", painted.tiles);
}

#[test]
fn rows_that_stay_the_same_keep_their_stamp() {
    let (w, h) = (8u32, 6u32);
    let mut rgba = vec![200u8; (w * h * 4) as usize];
    let pixels = Pixels::new();
    let mut images = ImageAtlas::default();
    pixels.set(w, h, rgba.clone());
    let p = images.place(&pixels, [8.0, 6.0]).expect("places");
    let first: Vec<u64> = images.regions(p.page).next().expect("a region").rows.to_vec();
    assert!(first.iter().all(|&s| s == first[0]), "a new slot takes every row");
    rgba[(3 * w * 4 + 5) as usize] = 1;
    pixels.set(w, h, rgba.clone());
    images.place(&pixels, [8.0, 6.0]).expect("places");
    let r = images.regions(p.page).next().expect("a region");
    for y in 0..h as usize {
        if y == 3 { assert!(r.rows[y] > first[y], "the changed row has a newer stamp"); } else { assert_eq!(r.rows[y], first[y], "row {y} kept its stamp"); }
    }
    assert_eq!(r.latest, r.rows[3]);
    let latest = r.latest;
    // The same bytes again: nothing newer.
    pixels.set(w, h, rgba);
    images.place(&pixels, [8.0, 6.0]).expect("places");
    assert_eq!(images.regions(p.page).next().expect("a region").latest, latest);
}
