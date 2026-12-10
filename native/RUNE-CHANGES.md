# Rune, changed: what was kept

Watching screens without a graphics card, most of the processor went to
Rune's software painter, and RELEASE.md named four changes inside Rune
that would take most of it away. A trial (the branch
`claude/native-rune-trial`, December 2026) made them on a copy of Rune,
one commit each, and measured each. Three were kept and are built here:
Rune's crates `rune` and `rune-image` come from a copy in
`../third_party/rune/` that carries them (its `README.md` says what it is
and how to carry it). The fourth was measured and dropped. This is the
trial's report, kept as the record of why; where it speaks of the
branch, it means the trial.

## Rune's licence

Rune is under the MIT licence at the commit Cargo.toml takes
(`2f15e4a906489e6d6c84498fd1c01d819132466e`, `LICENSE`: "Copyright (c) 2026
Anomaly"; `license = "MIT"` in its workspace). The licence gives anyone
who has a copy the right "to use, copy, modify, merge, publish, distribute,
sublicense, and/or sell copies", on one condition: the copyright notice
and the permission notice are included "in all copies or substantial
portions of the Software". It comes with no warranty. So:

- **Patching it** is allowed, privately or in public.
- **Keeping a copy in this repository** (vendoring) is allowed, with
  `LICENSE` beside it. Schatter is AGPL-3.0-or-later; MIT code may be part
  of it, and keeps its own notice: the files copied stay MIT.
- **A fork** (a repository of its own with these changes, taken as the git
  dependency) is allowed on the same condition.
- What the copied crates bundle has licences of its own, which go with
  them: `crates/rune/assets` holds Inter and IBM Plex Mono with their
  licence files (SIL Open Font License), and the cursor pictures under
  `crates/rune/src/input/cursor` come from Chromium (BSD 3-clause, quoted
  in `THIRD_PARTY_NOTICES.md`). Both files are copied with the crates.
- Rune takes no pull requests: its README asks for an issue describing
  the bug or idea instead ("our agents usually turn it around fast").
  The licence does not touch this; it is how changes reach Rune itself.

## How it is built

`third_party/rune/` holds Rune's crates `rune` and `rune-image` as
they are at that commit (the two the changes touch), Rune's `LICENSE` and
`THIRD_PARTY_NOTICES.md`, and a workspace manifest of its own: Rune's root
manifest from `[workspace.package]` on, with the crates not copied taken
from git at the same commit. `native/Cargo.toml` takes the two copies in
place of the git dependency:

```toml
[patch."https://github.com/anomalyco/rune"]
rune = { path = "../third_party/rune/crates/rune" }
rune-image = { path = "../third_party/rune/crates/rune-image" }
```

`Cargo.lock` changed by two lines: the `source = "git+…"` line of the
entries `rune` and `rune-image` went (a path dependency has none);
versions, dependencies and every other entry stayed. It was made with
`cargo metadata` after the patch was added, never `cargo update`, and the
build runs `--locked`. Taking the patch section away and putting the two
lines back undoes it.

Two things needed care. Cargo takes the repository's workspace for a path
dependency (the root `Cargo.toml`, which has no `workspace.dependencies`),
so each copied manifest names its own root with one line,
`workspace = "../.."`. And Rune's own tests read files across its whole
repository (the vendored crates, other crates' sources), so they do not
build in the copy: `native/rune-tests.sh` lays the two crates over a
copy of cargo's checkout of Rune and runs the painter's, the X11 frames'
and the image atlas's tests there, in Rune's workspace and lock, then the
X11 test below on four X servers. Built as a path dependency, Rune's own
warnings show (one, about `Availability::Unavailable`, at this commit);
the git dependency hid them. Since `native.yml` runs clippy with
`-D warnings`, that one is allowed on the variant itself in the copy,
with a comment saying whose it is.

Two more things came with keeping the copy. The copied manifests name
Rune's repository (the git dependency had it from its source), and
`packaging/notices.sh` takes a path dependency under `third_party/` for
a copy rather than Schatter's own, so the packages still carry Rune's
`LICENSE`, `THIRD_PARTY_NOTICES.md` and font licences for these two
crates and name Rune's repository for them.

## The changes

In the order of the commits, smallest first, except that the fourth needs
the third (RELEASE.md names them in another order: there the own buffer is
the second and shared memory the fourth). Lines are the code's; the tests
are counted apart.

| | code | tests |
|---|---|---|
| 1. An opaque image drawn whole a row at a time | +115 −7 | +154 |
| 2. X11 frames through shared memory (MIT-SHM) | +123 −8 | +80 |
| 3. Damage by the rows of a picture that changed | +131 −10 | +135 |
| 4. A streaming picture drawn from its own buffer | +108 −10 | +66 |

Together +477 −35 lines of code in seven files of Rune, and 435 of tests.
The first three are in the copy, as the commits a6f7d84, aa771d1 and
c86e96d (their subjects still say "rune-trial"); the fourth is not.

### 1. An opaque image drawn whole a row at a time

`render/cpu_boot/raster.rs`, `Painter::image`. The painter shaded each
pixel of an image as the GPU's shader does: the rounded box's distance,
the clip, the texel through sRGB tables, a blend in floats, then rounded to
8 bits. For an image drawn nearest, untinted, at full opacity and into the
window itself, a pixel well inside its box and clip (two pixels and its
corners' reach from its edges) whose texel is opaque comes out as one byte
per channel, whatever lay under it: the texel's sRGB round trip in the
target's steps, which is a table of 256. Such pixels now go a row at a
time through that table (`raster::Opaque`); any other pixel, a texel that
is not opaque among them, goes the old way.

The window's bytes are the same. `opaque_tests.rs` paints fifteen scenes
with the row path and without it (at whole and broken origins, scaled up
and down, square, rounded and continuous corners, clipped, cropped,
premultiplied, under and behind boxes, past the window's edges,
degenerate) and every byte value through the table, each from scratch and
with the retained painter, compares the bytes, and checks that the row
path drew the pixels it should have.

### 2. X11 frames through shared memory

`platform/cpu_frames/x11.rs`. Frames went to the X server as `PutImage`
requests: every changed row through the socket, cut into strips of the
largest request, and a part of a row copied into a strip first. Where the
server has MIT-SHM 1.2 and the connection passes file descriptors, the
frame's buffer is a memfd both sides map (`ShmAttachFd`), and a frame is
put from it by its place (`ShmPutImage`). The buffer is written again only
once the server has read it: its completion event, or a round trip when
that has not come yet.

It falls back to the socket wherever that does not hold: a server without
MIT-SHM or with an older one, a display reached over TCP (no descriptor
passes, so the attachment fails), a server that refuses the memory, and
`RUNE_X11_SHM=0`. A test puts frames whole, in part and at a new size to a
window on the display it finds and reads them back with `GetImage`;
`rune-tests.sh` runs it on Xvfb with MIT-SHM (frames went through
shared memory), with `-extension MIT-SHM`, over TCP (`127.0.0.1:N`) and
with `RUNE_X11_SHM=0` (the socket, all three). A remote display of a
real network was not tried; over TCP to localhost is the same case for
the code (descriptors cannot pass).

### 3. Damage by the rows that changed

`rune-image/src/pixels.rs`, `render/cpu_boot/damage.rs`, `painter.rs`.
Each frame the painter hashed every texel of every image into the tiles
it covers, and a picture that changed repainted every tile it covers.
Now the atlas compares each row of a new frame with the slot's last one
before copying it: a row that is the same is not copied and keeps its
stamp, one that differs takes the atlas's next stamp, a new slot stamps
every row. The scene carries each slot's stamps. An image in a slot no
longer hashes its texels: a tile takes the newest stamp of the rows it
can sample (those nearest or bilinear sampling reaches from its pixel
rows, a row more on each side; every row when the image wraps). That
grows exactly when one of those rows changed, so no tile is left stale,
and it is not a hash: nothing can collide. A frame that only recolours
repaints, for a picture whose rows changed, only the tiles whose hash
moved. An image outside a slot is hashed as before.

`rows_tests.rs` feeds a retained painter 60 frames of a picture drawn four
ways (pixel for pixel, doubled, bilinear and smaller off the grid,
repeated), each changing a few rows or none, some frames placed and not
painted (as when the window had no buffer), and compares each frame with a
painting from scratch; it checks that a change of one row repaints the 19
tiles over it of 45 (counted by hand in the test), and that rows that stay
keep their stamp. One of Rune's atlas tests counts the rows the copy loop
visits; the hook it uses is still called for every row.

The screens `measure.sh` shares are a moving disc, a bar that grows and
lines of text that stay, encoded and decoded: rows outside the disc and
the bar come out of the decoder the same, so much of each frame stays. A
screen where everything moves (a film) gains nothing from this change.

### 4. A streaming picture drawn from its own buffer (not kept)

Measured, and left out of the copy (see "What was decided"). What it did:
`rune-image/src/pixels.rs`, `raster.rs`, `window/linux/cpu_frame.rs`. A
new frame of a `Pixels` was copied into the atlas's page for the painter
(since change 3, its changed rows). With `ImageAtlas::draw_in_place`, which
the Linux CPU window switches on and nothing else does, the slot holds the
frame itself until the next one, compares that one's rows with it for the
stamps, and copies nothing; the painter samples the frame at texel
coordinates moved by the slot's origin (whole numbers, so exactly). A GPU
upload, or anything that reads the page, still gets the frame: it is
copied into the page first. So that a stream still allocates nothing,
`Pixels::replace`, finding the frame it replaces held by such an atlas,
keeps it aside and gives back the one kept before, which the atlas has let
go of by then; a `Pixels` no atlas draws in place keeps Rune's contract
(a frame a copy holds is freed when the copy ends), which two of Rune's
tests check.

The tests run change 3's 60 frames and change 1's fifteen scenes drawn in
place and compare them with the copies; a stream gets 17 or more of 20
buffers back; a GPU upload and a reader of the page see the frame.

## What it measured

`measure.sh` with `MEASURE_ONLY=watch+quiet` (a mode the trial added:
the screens, and idle, the long history and the busy channel before them)
and `MEASURE_WEB=0`, on four cores of a Xeon at 2.1 GHz with 15 GB and no
graphics card, Xvfb with MIT-SHM, as in RELEASE.md. Processor in per cent
of one core; each build was run two or three times (the later runs with
`MEASURE_APP`, the same binaries), and every run is given, first run
first. The session moved to another machine of the same kind halfway; the
third run of "before" (70 % at 720p30, the filled window drawn at 30
frames a second for 193 %) is the odd one out, from the first machine, and
nothing else explained it. The columns add the changes in the order of the
commits: 1 the opaque image, 2 shared memory, 3 damage by rows, 4 the
picture's own buffer. What is built now is the column "1+2+3".

| | before | 1 | 1+2 | 1+2+3 | all four |
|---|---|---|---|---|---|
| idle | 0.2, 0.2, 0.2 | 0.2, 0.2 | 0.2, 0.2 | 0.2, 0.3 | 0.2, 0.2, 0.2 |
| busy channel | 5.1, 5.4, 4.6 | 5.2, 5.6 | 4.5, 5.2 | 4.7, 5.2 | 4.5, 4.8, 4.9 |
| in a call of five | 7.8, 8.7, 6.0 | 7.6, 8.3 | 7.6, 7.8 | 7.6, 8.6 | 7.0, 7.8, 7.7 |
| long history, seconds of processor | 4.3, 4.4, 3.8 | 4.7, 5.1 | 4.0, 4.1 | 4.1, 4.8 | 4.0, 4.0, 4.1 |
| 1280 × 720 at 30 | 88, 84, 70 | 50, 55 | 44, 50 | 34, 36 | **31, 33, 36** |
| 1920 × 1080 at 30 | 93, 90, 77 | 55, 60 | 51, 58 | 46, 47 | **40, 40, 45** |
| 1920 × 1080 at 60 | 160, 159, 140 | 95, 106 | 82, 103 | 72, 77 | **65, 74, 76** |
| … frames drawn a second | 56, 57, 59 | 58, 59 | 59, 59 | 59, 59 | 62, 62, 59 |
| two screens of 1280 × 720 | 58, 59, 48 | 45, 44 | 35, 44 | 33, 37 | **34, 34, 36** |
| six screens of 1280 × 720 | 98, 96, 78 | 69, 78 | 66, 77 | 57, 66 | **60, 62, 64** |
| … frames drawn a second | 53, 58, 59 | 59, 60 | 56, 59 | 60, 61 | 59, 59, 61 |
| 1920 × 1080 at 30 filling the window (1600 × 1000) | 154, 154, 193 | 111, 124 | 105, 120 | 80, 87 | **73, 78, 78** |
| … frames drawn a second | 19, 20, 30 | 30, 29 | 31, 28 | 30, 30 | 32, 32, 30 |
| memory after start, MB | 143, 137, 137 | 142, 136 | 140, 134 | 139, 134 | 139, 134, 134 |
| memory watching six screens, MB | 288, 277, 291 | 299, 270 | 276, 266 | 277, 265 | 277, 268, 267 |

Run once more on the tree as it is kept (the three changes on this
repository's newer program, December 2026; the same mode, Xvfb with
MIT-SHM, four cores of a Xeon at 2.1 GHz with 15 GB): idle 0.2 %, the
busy channel 4.8 %, the call 7.5 %, the long history 4.0 s of processor;
1280 × 720 at 30 32.5 %, 1920 × 1080 at 30 41.7 %, at 60 70.9 % (61
frames drawn a second), two screens 33.6 %, six 60.7 % (57 frames), the
filled window 75.2 % (32 frames); memory 140 MB after start and 276 MB
watching six screens. That is the column "1+2+3", at its low end or
under it.

Under Wayland (`MEASURE_DISPLAY=wayland` of `measure.sh`, the same mode and
machine: the program a native Wayland client of a headless Sway with the
pixman renderer, no `DISPLAY`; RELEASE.md has the table and the proof), the
build as it is kept, two runs, with an X11 run of the same build beside
them: 1280 × 720 at 30 28.2 and 30.9 % (X11 27.6), 1920 × 1080 at 30 34.5
and 38.4 % (34.7), at 60 62.7 and 66.4 % (58.5), two screens 30.0 and
32.7 % (28.1), six 51.5 and 59.8 % (49.1), the filled window 60.0 and
67.4 % (64.5), every size at the frame rate of X11, the filled window all
30 pictures; idle 0.1 %, the busy channel 3.4 and 3.2 %, the call 6.3 and
6.7 %; memory 162 MB after start and 300 MB watching six screens (X11:
140 and 291; of the 22 after the start, 6 MB are the larger window and its
three `wl_shm` buffers and 17 how PSS counts pages that Xvfb maps too,
see RELEASE.md). So the changes that apply there (1 and 3: the second is
X11's alone) leave Wayland where X11 stands with all three, a few points
above it at most sizes (about the spread between runs), and the decoder
the largest part, as on X11. What is not measured is Wayland before the
changes: no such build was kept, so the gain on Wayland is not a figure
here, only that its cost now is close to X11's. A real compositor with a
graphics card, and Windows, are not measured either.

Each change alone, from the column before it (its first run):

| | its share of 1280 × 720 at 30 | of the filled window |
|---|---|---|
| 1. opaque image a row at a time | 88 → 50 % | 154 % at 19 frames → 111 % at 30 |
| 2. shared memory | 50 → 44 % | 111 → 105 % |
| 3. damage by rows | 44 → 34 % | 105 → 80 % |
| 4. the picture's own buffer | 34 → 31 % | 80 → 73 % |

The first change is most of it, and the only one that changes what is
drawn on time: the window filled with a screen now draws all 30 pictures
where it drew 19. The third is the next largest, on screens like these,
where much of each picture stays. The second and the fourth are a few
points each; the fourth is inside the spread of the runs except for the
filled window. Idle, the busy channel, the call and the history cost what
they did; memory is the same or a little lower (no page copy of the
filled screen, once the fourth is in).

The web client in Chromium needed 60 % for the browser's 1280 × 720
screen when RELEASE.md was measured; the program needs about a third of a
core for the same size now. The browser's own screen was not measured
here (that part of `measure.sh` needs a sharing Chromium, left out with
`MEASURE_WEB=0`); the screens shared by members made of the core were.

Everything that tests the program also passed on the trial's build with
all four: `cargo test --locked --workspace` (638 tests), `e2e.sh`,
`interop.sh` (25 checks, none skipped), `screens.sh` and
`cargo clippy --locked --workspace --all-targets` (clean but for Rune's
own warning above), besides the script now called `rune-tests.sh`
(Rune's 47 painter and frame tests, 102 atlas tests, and the X11 test on
four servers). With the three kept, on this repository's newer tree
(December 2026), the same passed again: `cargo test --locked --workspace`
(672 tests, none failed), `e2e.sh`, `interop.sh` (25 checks, none
skipped), `screens.sh`, clippy for Linux and for Windows with
`-D warnings`, and `rune-tests.sh` (44 painter and frame tests, 102 atlas
tests, and the X11 test on the four servers: shared memory on the first,
the socket on the others).

## What stayed slow

By thread (`measure.sh` prints it), 1280 × 720 at 30, before and after
all four (the trial gave no such breakdown for "1+2+3", what is built
now): Rune's painting threads (`rune-cpu-paint`) from 39 to 5 %, the
window's thread (which also paints, and hands Rune each picture) from 24
to 6 %, the decoder with the conversion 17 and 14 % (the same work), the
sound 4, the network 3. The decoder is now the largest part everywhere:
37 of 65 % at 1920 × 1080 and 60 a second, 38 of 60 % for six screens, 41
of 73 % for the filled window. That is OpenH264 and the conversion to RGBA
(`schatter_video`), which this trial did not touch.

What is left in Rune: the filled window still paints 16 % on its threads
(1600 × 1000 pixels at 30 a second, the rows that changed), and the
window's thread 9 to 11 % for building the frame. A screen where every row
changes each picture (a film, a scrolled page) gets nothing from change 3
and costs what it cost after change 2. A picture that is scaled down by
Rune, or drawn bilinear, rounded at the corners or under something
translucent, takes the old path in its edges or whole; Schatter makes its
pictures at the size they are drawn, nearest, so its screens take the new
path in all but a frame of two pixels.

## What keeping them would cost

Rune moves fast and has no releases. The pin is from 27 November; by 8
December its `dev` branch had 1121 commits more, and every file the trial
changes had changed upstream (`pixels.rs` by 358 lines in and 777 out:
the atlas moved into a file of its own, `atlas.rs`). Applied with
`git apply --3way` to that day's `dev`:

| | at `dev` of 8 December |
|---|---|
| 1. opaque image | one conflict in `raster.rs`, 36 lines |
| 2. shared memory | one conflict in `x11.rs`, 14 lines; the feature line in `Cargo.toml` moved (x11rb is optional now) |
| 3. damage by rows | the atlas part done again by hand in `atlas.rs` (about 40 lines); conflicts in `damage.rs` (20 lines) and `painter.rs` (three, 77 lines) |
| 4. own buffer | the same atlas part done again; a conflict in `raster.rs` |

None of this is hard, and all four still apply in substance: upstream's
`dev` still draws an image pixel by pixel, hashes every texel and puts X11
frames through the socket. But at that pace each move of the pin is some
hours of merging, then `rune-tests.sh`, the program's tests and a
measurement, and the more often the pin moves, the less each costs.
Upstream also added two things near changes 3 and 4 since the pin
(`Pixels::update_rects`, a producer's changed rectangles with a history of
them per frame, and `Pixels::set_shared`, a frame shared without a copy on
the GPU path); a move of the pin should look at building on those rather
than carrying a second way.

The copy itself costs the repository 30 MB of Rune's sources (the two
crates whole: their tests and assets are part of what Cargo builds), and
each pin move is a fresh copy with the changes made again.

## Ways to keep them

- **A fork taken as the git dependency.** The changes as commits on a
  branch of a repository the project holds (a fork of Rune), and every
  `rev` in `native/Cargo.toml` pointing there, `[patch.crates-io]`
  included; nothing of Rune in this repository. A pin move is a rebase of
  a few commits onto Rune's newer commit, with git's own conflict
  handling and Rune's whole test suite in place. Cargo.lock names the
  fork's commit. This is the cleanest way to carry patches for long.
- **Patches applied at build.** `native/rune/*.patch`, applied by a
  script to cargo's checkout before building. It keeps the repository
  small, but it changes files in `~/.cargo/git/checkouts`, which Cargo
  treats as read-only and shares with every other build on the machine;
  `--locked` and CI caches do not see it, and a patch that no longer
  applies fails the build in the middle. Not recommended.
- **A copy in the repository**, as is done now: simple and
  self-contained, and it builds anywhere offline once fetched, but 30 MB
  per copy in the history, and a pin move is a new copy rather than a
  rebase.
- **Asking Rune's authors.** Rune takes issues, not pull requests, and
  says its agents turn them around fast. Each change is small and stands
  on its own, and none is particular to Schatter: any app that shows
  video or a remote screen on the CPU painter gains the same. An issue
  per change, with the numbers here and the tests, costs the least to
  keep: nothing, once it is in.

## What was decided

The trial recommended: keep changes 1, 2 and 3; drop 4. The first three
take watching a screen of 1280 × 720 from 84 to 88 % of a core to about a
third, and the filled window from 19 pictures a second at 154 % to all 30
at about 80 %; the fourth adds a few points inside the noise, and it
changes what `Pixels::replace` hands back and when, which is the riskiest
part of the trial.

That is what was done: the three are kept, the fourth is not, and they
are carried as the copy in `third_party/rune/` for now, the simplest of
the ways above and the one that needed nothing outside this repository.

Two parts of the recommendation stand, and are open. Ask Rune for them:
three issues, one per change, each with what it does, its size, its
numbers and its test, saying for change 3 that it could build on
`update_rects` instead. And while they are not in Rune, a fork taken as
the git dependency, with the three commits rebased at each move of the
pin, is the better home than the copy, once there is one; move the pin
often, so that each rebase stays small, and drop each change (and the
allowed warning) as Rune takes it.

## A fourth change, a fix

Later, and not part of the trial: the copy also carries a fix of a few
lines to Rune's own code, change 4 in `../third_party/rune/README.md`.
On Wayland a window drawn on the CPU that was still moving after a frame
asked for no next frame: `settle` in `window/linux/cpu_frame.rs` left the
next one to the compositor's frame callback, which paces a redraw that
is asked for and asks for none. The motion stopped after its first step,
and went on only when something else woke the window; in Schatter the
window's clock, once a second. A person saw it as a message row's hover
fill and toolbar left behind, part faded, for up to a second after the
pointer moved to another row (on X11 a timer asks, and the fade is a
train of frames). `settle` now asks for the redraw, as Rune's GPU frames
do.

`tests/hover.rs` (run by `wayland.sh`) found it and guards it: the
program in a headless Sway, a virtual pointer moved over the message
list 47 times (from row to row, quickly and slowly, off the list and
back, and while a message arrives), and a second after each move the
screen compared with the picture it should be. Before the fix 6 and 5
of 47 were wrong in two runs with the copy (a third stopped at its first
wrong picture), and 7, 5 and 7 in three with Rune from git without the
copy, every one right again three seconds later; so the fault is Rune's, not the
three changes'. After it none of 47 was wrong in each of five runs, and
a move draws about ten frames where it drew about four. Rune should be
asked for it with the other three, and it is dropped as soon as Rune's
`settle` asks for the frame itself.

## A fifth change, a fix

Change 5 in `../third_party/rune/README.md`. A later launch hands itself
to the running one; `handoff::deliver` (`open_url/instance.rs`) took a
launch that came before the event loop ran (between claiming the pipe or
socket and the first window, which on Windows' runner takes seconds) for
one that came after the loop had ended. The process counted as exited for
good: that launch went to a new detached process, and so did every later
one, links included, so `App::on_reopen` never ran. A reopen that comes
before the loop is now kept and sent when it starts (several as one).
D-Bus already guarded this case. `tests/windows_shell.rs` found it on
Windows, where it starts the second as soon as the first has its
identity; a unit test in `open_url/instance/handoff_tests.rs` (run by
`rune-tests.sh`) guards it. Rune should be asked for it with the others.

## A sixth change, an addition

Change 6 in `../third_party/rune/README.md`. The web client puts a dotted
line under words it explains (`.term`, `text-decoration: underline
dotted`); Rune draws underlines solid only, so `rich.rs` underlined every
other letter of such words, which made dashes the width of a letter. A
text can now ask for its underlines dotted (`El::dotted_underlines`): the
painter turns the underline's rects into one-pixel dots a pixel apart, a
pixel lower, as Chromium draws them. A few lines in the painter; the
underlines themselves still come from `rune-text`, unchanged. Unit tests
in `runtime/paint/dotted_tests.rs` (run by `rune-tests.sh`). Rune could be
asked for a `Span` with an underline style of its own.

## An eighth change: files opened on Windows

Change 8 in `../third_party/rune/README.md` (change 7 only says, in a
debug build, which words run out of their box). `App::on_open_files` was never called on Windows, where a desktop starts
the program with the whole path of the file opened with it (`"%1"`).
`open_url/instance.rs`'s `sort_with` now takes an argument that is a whole
path to a file there for a file opened (`local_file`), from this start and,
with `rune::single_instance`, from a later one handed to the running
program. Schatter needs it for an identity's file (`.schatter-identity`).
A unit test in `open_url/instance/file_uri_tests.rs` (run by
`rune-tests.sh`) guards `local_file`. Rune could be asked for it.
