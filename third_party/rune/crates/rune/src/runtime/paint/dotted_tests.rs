//! `El::dotted_underlines`: a span's underline drawn as dots, its backgrounds left alone.
use super::dot_underlines;
use crate::Color;
use crate::text::{Deco, PaintedDeco};

fn deco(rect: [f32; 4], radius: f32) -> PaintedDeco {
    PaintedDeco { deco: Deco { rect, color: Color::WHITE, radius }, ring: None, corners: None, byte: 3 }
}

#[test]
fn an_underline_becomes_dots_a_pixel_apart_and_a_pixel_lower() {
    // Before `from`, someone else's line; then a span's background and its underline.
    let mut decos = vec![deco([0.0, 10.0, 8.0, 1.0], 0.0), deco([10.0, 0.0, 20.0, 12.0], 4.0), deco([10.0, 14.0, 9.0, 1.0], 0.0)];
    dot_underlines(&mut decos, 1, 1.0);
    let rects: Vec<[f32; 4]> = decos.iter().map(|d| d.rect).collect();
    assert_eq!(
        rects,
        vec![
            [0.0, 10.0, 8.0, 1.0],
            [10.0, 0.0, 20.0, 12.0],
            [10.0, 15.0, 1.0, 1.0],
            [12.0, 15.0, 1.0, 1.0],
            [14.0, 15.0, 1.0, 1.0],
            [16.0, 15.0, 1.0, 1.0],
            [18.0, 15.0, 1.0, 1.0],
        ]
    );
    assert!(decos[2..].iter().all(|d| d.color == Color::WHITE && d.byte == 3));
}

#[test]
fn at_twice_the_scale_the_dots_are_twice_as_big() {
    let mut decos = vec![deco([4.0, 20.0, 8.0, 2.0], 0.0)];
    dot_underlines(&mut decos, 0, 2.0);
    let rects: Vec<[f32; 4]> = decos.iter().map(|d| d.rect).collect();
    assert_eq!(rects, vec![[4.0, 22.0, 2.0, 2.0], [8.0, 22.0, 2.0, 2.0]]);
}

#[test]
fn a_line_with_no_width_or_a_broken_one_draws_nothing() {
    let mut decos = vec![deco([4.0, 20.0, 0.0, 1.0], 0.0), deco([f32::NAN, 20.0, 8.0, 1.0], 0.0), deco([4.0, 20.0, f32::INFINITY, 1.0], 0.0)];
    dot_underlines(&mut decos, 0, 1.0);
    assert!(decos.is_empty());
}
