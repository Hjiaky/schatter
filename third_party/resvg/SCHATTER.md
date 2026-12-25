# resvg 0.45.1, made to draw as Chromium does

This is a copy of [resvg](https://github.com/linebender/resvg) 0.45.1 as
crates.io has it. resvg is under the Apache License 2.0 or the MIT licence
(`LICENSE-APACHE`, `LICENSE-MIT` here); the files here stay under those
licences, not Schatter's. `native/Cargo.toml` and `android/rust/Cargo.toml`
take resvg from here (`[patch.crates-io]`), and their `Cargo.lock`s differ
from crates.io's resvg by two lines: its entry has no `source` and no
`checksum`.

The program draws the pictures out of cases (`native/crates/skin`) from the
same SVG the web client writes (`client/src/lib/skin.ts`); a browser draws
it there, resvg here. Several finishes came out wholly otherwise: haze all
but empty, flames without their flames, and the noise of smoke, camo,
marble and tempered not turned with its shape. Changes 1 to 3 mended that.
Changes 4 to 9 take what was left away: the same noise at the same place to
the byte, the same blur, the same sums. What still differs is the edge of a
shape by a few of 255 steps, where Chromium differs from itself as much
between a machine with a graphics card and one without.

`node native/skins.mjs --pixels` measures it, finish by finish, against the
Chromium that is installed, and
`skin::tests::every_finish_is_drawn_as_a_browser_draws_it` holds the
program to pictures Chromium drew (`native/tests/skins`), and fails on the
release as it was. Each change is marked `Schatter:` in the source; files
that are wholly new say so in their first line. Changes 1 to 4 and 6 to 7
hold for everything resvg draws (Rune draws its SVG with it too); 5, 8 and
9 only for `render_fine`, which only the pictures out of cases ask for.

**1. `feDisplacementMap` takes its scale once** (`mod.rs`,
`apply_displacement_map`). The canvas's scale was worked out with the
primitive's scale in it, and `displacement_map::apply` multiplied by the
primitive's scale again: a scale of 49 moved points by 49², out of the
picture. And the map is read with its colours not premultiplied, as the
Filter Effects specification says ("using non-premultiplied color values
of in2") and browsers do.

**2. `feTurbulence` follows the whole transform** (`mod.rs`,
`apply_turbulence`; `turbulence.rs`, `apply`). A pixel was taken back to
the user space through the transform's scale and offset alone, so noise on
a turned shape did not turn. It is now taken through the whole inverse
transform, at the pixel's centre and half a unit of the user space on, as
Skia takes it (`perlin_noise`). And a colour is multiplied by its alpha
before it is a byte, not after.

And it takes the column of the lattice numbered 255 for 256
(`turbulence.rs`, `noise2`), as Skia does on a graphics card, where it
reads the lattice from a texture. The specification does not, nor does Skia
without a card: Chromium itself draws the noise of two to six in a hundred
of those finishes partly otherwise with a card and without one. Nearly
everybody has one, so that is what is drawn here.

**3. The noise starts at the layer's corner** (`mod.rs`,
`apply_turbulence`). Every result of a filter is a picture of the layer it
is drawn on, starting at the layer's corner, and so is the noise drawn
onto it; but it was worked out from the corner of the filter's region.
The two are one place unless the layer was cut to its largest size (four
times the canvas), as a large turned shape is: then the noise was shifted.

**4. Noise that is given its colours is one step** (`noise.rs`, new;
called from `mod.rs`, `apply`; `turbulence.rs`, `Field`;
`component_transfer.rs`, `tables`). A filter of `feTurbulence`,
`feColorMatrix` (a matrix) and `feComponentTransfer` in sRGB, which is what
smoke, camo, marble and tempered are, is drawn as Skia draws it: the noise
as a picture of its own, upright; laid down turned, between its four
nearest points; only then coloured, in floats, a byte only at the look into
the table and at the end. Drawn step by step, camo's hard edges lay up to a
pixel elsewhere. It also needs nothing outside the canvas
(`render.rs`), and takes a twentieth of the time.

**5. Shapes filled by `fine.rs`** (new; `path.rs`, `fill_fine`), only with
`render_fine`: the edge by how much of a pixel is covered, counted finer
than tiny-skia's sixteen; gradients worked out at every pixel and dithered
eight by eight, as Skia does (what a filter moves about starts its dither
where a browser's layer starts: `filter::reach`); a pattern's tile made of
whole pixels and laid between its points.

**6. A Gaussian blur as Skia's** (`gauss.rs`, new; `mod.rs`, `apply_blur`):
below a deviation of 2 the curve itself, as with a graphics card; from
there three boxes, exactly as without one. resvg's own two stay for what is
wider than 135.

**7. Colours keep their fractions** (`mod.rs`, `through`,
`apply_color_matrix`; `component_transfer.rs`, `transfer`). The way into
linear colours and out of them, and a colour matrix, rounded a colour to a
byte three times where its alpha was not whole; now once. A table is filled
in double precision, as Blink fills it.

**8. Layers are laid down by Skia's sums** (`fine.rs`, `lay`, `lay_linear`;
`render.rs`), only with `render_fine`. tiny-skia rounds up at each, so many
faint layers one on another came out lighter.

**9. One shape with an opacity is no layer** (`render.rs`; `path.rs`,
`render_faded`), only with `render_fine`: its paint has the opacity, as in
Chromium.

And one attribute in `lib.rs` allows two warnings of a newer compiler than
this release knew, since a path dependency shows them.

To move to a newer resvg: look for each in its source (none was
reported upstream from here), copy the new release here, apply what is
still wrong, and run the test and the script above.
