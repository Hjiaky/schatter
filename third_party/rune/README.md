# Rune's `rune` and `rune-image`, with six changes

This is a copy of two crates of [Rune](https://github.com/anomalyco/rune),
`rune` and `rune-image`, as they are at commit
`2f15e4a906489e6d6c84498fd1c01d819132466e`, the commit `native/Cargo.toml`
takes Rune at. Rune is under the MIT licence, "Copyright (c) 2026
Anomaly" (`LICENSE` here); what the crates bundle has licences of its own:
the fonts in `crates/rune/assets` carry theirs (SIL Open Font License),
and the cursor pictures from Chromium are quoted in
`THIRD_PARTY_NOTICES.md`. The files here stay under those licences, not
Schatter's.

`native/Cargo.toml` takes the two crates from here in place of the git
dependency (`[patch."https://github.com/anomalyco/rune"]`); every other
crate of Rune still comes from git at the same commit. `Cargo.toml` here
is a workspace of its own: Rune's root manifest from `[workspace.package]`
on, with the crates not copied taken from git at that commit. Each copied
manifest names that root (`workspace = "../.."`), since Cargo would
otherwise take the repository's. `native/Cargo.lock` differs from the git
dependency by two lines: the entries `rune` and `rune-image` have no
`source`.

The copy is Rune's but for three changes to its CPU painter and its X11
frames, which make watching a shared screen without a graphics card cost
about a third of a core where it cost 84 to 88 % (`native/RUNE-CHANGES.md`
has the measurements), a fourth, a fix of a few lines to how a window
drawn on the CPU asks for its next frame on Wayland, a fifth, a fix of
a few lines to a later launch's hand-over to the running process on
Windows and Linux, a sixth, an addition of a few lines that draws a
text's underlines dotted where it asks for that, and for one attribute in
`platform/wayland/primary_selection/machine.rs` that allows Rune's own
warning at this commit (`Availability::Unavailable` is constructed only by
its tests): a path dependency shows Rune's warnings where the git
dependency hid them, and `native.yml` runs clippy with `-D warnings`.

## The changes

**1. An opaque image drawn whole a row at a time** (commit "rune-trial:
draw an opaque image whole a row at a time", a6f7d84;
`render/cpu_boot/raster.rs`). The painter shaded each pixel of an image
as the GPU's shader does, in floats. For an image drawn nearest, untinted,
at full opacity and into the window itself, a pixel well inside its box
and clip whose texel is opaque comes out as one byte per channel from a
table of 256, whatever lay under it; such pixels now go a row at a time
through that table, every other pixel the old way. The window's bytes are
the same, which `opaque_tests.rs` checks over fifteen scenes.

**2. X11 frames through shared memory** (commit "rune-trial: put X11
frames through shared memory where the server has it", aa771d1;
`platform/cpu_frames/x11.rs`). Frames went to the X server through the
socket as `PutImage` requests. Where the server has MIT-SHM 1.2 and the
connection passes file descriptors, the frame's buffer is a memfd both
sides map, and a frame is put from it with `ShmPutImage`; the buffer is
written again only once the server has read it. Anywhere else, a remote
display among them, and with `RUNE_X11_SHM=0`, frames go through the
socket as before.

**3. Damage by the rows that changed** (commit "rune-trial: damage a
picture by the rows that changed, not by its texels", c86e96d;
`rune-image/src/pixels.rs`, `render/cpu_boot/damage.rs`, `painter.rs`).
The painter hashed every texel of every image each frame, and a picture
that changed repainted every tile it covers. The image atlas now compares
each row of a new frame with the last one and stamps the rows that
changed; a tile repaints only when a row it can sample has a newer stamp.
A screen where every row changes (a film, a scrolled page) gains nothing
from this. `rows_tests.rs` compares 60 frames with paintings from scratch.

**4. Motion's next frame on Wayland** (`window/linux/cpu_frame.rs`:
`settle`, `next_frame`; `window/linux/cpu_frame_tests.rs`). A window
drawn on the CPU that is still moving after a frame (a hover's fade, a
scroll's glide) has to ask for the next one. With no compositor pacing it
(X11, or a Wayland frame that sent nothing) a timer a refresh interval
on asks; where the frame went to a Wayland compositor, Rune meant the
compositor's frame callback to pace the next frame (`winit` holds a
redraw until the callback comes) but asked for no redraw, so none came:
the motion stopped after its first step until something else woke the
window. In Schatter that is the window's clock, once a second, so a
message row the pointer had left kept its hover fill and toolbar, part
faded, for up to a second (`native/RELEASE.md`). `settle` now asks for
the redraw there, as Rune's GPU frames do (`host::draw`). It is upstream's
fault, not the other changes': the program built against Rune from git,
without the copy, shows it the same. `native/tests/hover.rs`, run by
`native/wayland.sh`, moves a virtual pointer over the message list of
the program in a headless Sway and compares the screen a second after
each move with the picture it should be: before the change 5 to 7 of 47
were wrong in each of five runs (three of them against Rune from git),
after it none of 47 in each of five; `next_frame`'s test is in
`cpu_frame_tests.rs`, which `native/rune-tests.sh` runs.

**5. A reopen that comes before the loop runs** (`open_url/instance.rs`:
`handoff::Reopens`, `deliver`, `on_relaunch`;
`open_url/instance/handoff_tests.rs`). The first process of the app
claims its pipe (Windows) or socket (Linux) in `single_instance`, long
before its loop runs: the window is made first, and the loop's
`resumed` only then installs what sends a later launch without links to
it as a reopen (`on_relaunch`). A launch handed over in between was
answered as taken, but `deliver` found nothing installed and took that
for a loop that had ended: it marked the process exited for good
(`exited`), so the launch, and every later one, went to a new process
(`relaunch::spawn_with`, its output discarded) that waited ten seconds
for this one to let go, handed itself back, and was sent on again;
`App::on_reopen` never ran. `Reopens` now keeps such a reopen (several
as one) until `on_relaunch`, which sends it to the loop; only a loop
that is gone (the send fails) still counts as ended. It is upstream's
fault: Windows' `native/tests/windows_shell.rs` starts the second
process as soon as the first prints its identity, before its window
is made, and on GitHub's Windows runner the first never printed `TRACE
reopened`; under Wine (which skips that hand-over) a client that sends
the second's message as soon as the pipe exists showed the same before
the change and `TRACE reopened` after it, and a launch after the window
showed it both times. D-Bus's `Activate` before the loop runs still only
keeps the token (`dbus.rs`), as it did. Its test is in
`handoff_tests.rs`, which `native/rune-tests.sh` runs.

**6. Dotted underlines** (`El::dotted_underlines`, `el/text.rs` and
`el/text_spec.rs`; `dot_underlines` in `runtime/paint/content.rs`;
`runtime/paint/dotted_tests.rs`). Rune draws a span's underline solid
only, and the underline's rects come from `rune-text`, which is not
copied here. A text that asks for it now has those rects, after they are
made, turned into dots a device pixel square, a pixel apart and a pixel
lower: a browser's `text-decoration-style: dotted`, which the web
client's words that are explained (`.term`) have. Other texts, and their
backgrounds, strikes and links, are drawn as before. Its tests are in
`dotted_tests.rs`, which `native/rune-tests.sh` runs.

**7. Words that run out of their box, said** (`note_overflow` in
`runtime/paint/content.rs`). In a debug build with `RUNE_TEXT_OVERFLOW=1`
the painter says once per text, on standard error, when its line is wider
than its own box or the nearest of three boxes around it, by how much and
where (a key or a role). Truncated, faded and edited texts are left out.
Nothing is drawn otherwise, and a release build has none of it.

**8. Files opened on Windows** (`sort_with` and `local_file` in
`open_url/instance.rs`; `receive_files` and `files_install` in
`open_url/incoming.rs`). `App::on_open_files` was never called on
Windows, which starts a program with the whole path of a file opened with
it. An argument that is a whole path to a file there is now a file
opened, from the first start and, with `single_instance`, from a later
one. Its test is in `open_url/instance/file_uri_tests.rs`, which
`native/rune-tests.sh` runs.

**9. A second window in a program with arguments of its own** (`runs_with`
in `tooling/args.rs`, called in `App::try_run_start`). `open_window` asks
`is_headless`, which read the process's arguments for Rune's flags, also
where the app had said with `App::args` that they are not: a debug build
of Schatter started with `--trace` ended with "--trace needs a value" when
a watched screen was taken out into a window. What the app runs with
answers now. A release build reads none of them and never ended.
`native/tests/e2e.rs` opens such a window in a program so started.

The first three commits were made as a trial on another branch and taken
over as they were; the names of their subjects are from then. Another
change, a streaming picture drawn from its own buffer instead of a copy
in the atlas, was measured there and not kept: it gained a few points
inside the spread of the runs, and it changed what `Pixels::replace`
hands back and when.

## Their tests

Rune's own tests read files across its whole repository, so they do not
build here. `native/rune-tests.sh` lays the two crates over a copy of
cargo's checkout of Rune at the pinned commit (any build of `native/`
fetches it) and runs the painter's, the X11 frames', the Linux CPU
window's frames', the hand-over's (`open_url::instance`), the dotted underlines' and the image atlas's tests there, in Rune's workspace and lock, then the X11 test on four Xvfb
servers: with MIT-SHM, without it, over TCP and with `RUNE_X11_SHM=0`.

## Moving the pin

Rune moves fast and has no releases; by 8 December 2026 its `dev` had
over a thousand commits more than the pin, and every file the first three
changes touch had changed. Moving the pin is a fresh copy of the two crates at the
new commit, this `Cargo.toml` made again from Rune's root manifest, the
`workspace = "../.."` line in each copied manifest, and the six changes
made again (the first three: `git apply --3way` of each commit's diff
applied, at that date, with a few conflicts each, and change 3's atlas
part done again by hand, since the atlas moved to `atlas.rs`; the fourth
and fifth are a few lines each, made again by hand). Upstream has since added
`Pixels::update_rects` (a producer's changed rectangles); change 3 should
look at building on it; change 4 is gone once Rune's `settle` for a CPU
frame asks for the next one where the compositor paces it; change 5 once
a launch without links before the loop runs reaches it. Then
`native/rune-tests.sh`, the checks in
`native/README.md`, and `measure.sh` once to see the gain kept. Every
`rev` in `native/Cargo.toml` moves together, and `native/Cargo.lock`
keeps the two lines without `source`.

## Where they should live

A copy is the simplest way to carry them, not the best: it costs the
repository Rune's two crates whole, and a move of the pin is a new copy
rather than a rebase. A fork of Rune holding the six changes as commits,
taken as the git dependency, is the better home once there is one; and
each change, and the allowed warning, should be dropped as soon as Rune
itself has it. Rune takes issues rather than pull requests; asking its
authors for the five, with the numbers and the tests, is still open.
