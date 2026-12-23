# resvg 0.45.1, with three fixes

This is a copy of [resvg](https://github.com/linebender/resvg) 0.45.1 as
crates.io has it. resvg is under the Apache License 2.0 or the MIT licence
(`LICENSE-APACHE`, `LICENSE-MIT` here); the files here stay under those
licences, not Schatter's. `native/Cargo.toml` takes resvg from here
(`[patch.crates-io]`), and `native/Cargo.lock` differs from crates.io's
resvg by two lines: its entry has no `source` and no `checksum`.

The program draws the pictures out of cases (`native/src/skin.rs`) from the
same SVG the web client writes (`client/src/lib/skin.ts`); a browser draws
it there, resvg here. Several finishes came out wholly otherwise: haze all
but empty, flames without their flames, and the noise of smoke, camo,
marble and tempered not turned with its shape. Three changes in
`src/filter/` make them come out as Chromium draws them;
`skin::tests::every_finish_is_drawn_as_a_browser_draws_it` holds the
program to pictures Chromium drew (`native/tests/skins`), and fails on the
release as it was. Each change is marked `Schatter:` in the source.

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
transform, at the pixel's centre as browsers take it.

**3. The noise starts at the layer's corner** (`mod.rs`,
`apply_turbulence`). Every result of a filter is a picture of the layer it
is drawn on, starting at the layer's corner, and so is the noise drawn
onto it; but it was worked out from the corner of the filter's region.
The two are one place unless the layer was cut to its largest size (four
times the canvas), as a large turned shape is: then the noise was shifted.

And one attribute in `lib.rs` allows two warnings of a newer compiler than
this release knew, since a path dependency shows them.

To move to a newer resvg: look for the three in its source (none was
reported upstream from here), copy the new release here, apply what is
still wrong, and run the test above.
