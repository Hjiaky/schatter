# Review 13: native media pipeline — gap report

Reviewer area 13 of 20. Review only: no code was changed. Read against
`CLAUDE.md` ("The core trusts no server"; "`native/` is held to the same:
what arrives from a server, as a frame or as media, ends a call or a
connection at worst, and starts no more threads, queues or pictures than
`docs/ARCHITECTURE.md` → 'The native client' names") and
`docs/ARCHITECTURE.md` → "Voice", "Screen sharing", "The native client",
"Known gaps".

## 1. Scope

Read in full (non-test code), at `main` as cloned for this review:

- `native/crates/audio/src/`: `mixer.rs`, `devices.rs`, `codec.rs`,
  `echo.rs`, `stereo48.rs`, `loopback.rs`, `lib.rs`
- `native/crates/video/src/`: `lib.rs`, `codec.rs`, `nal.rs`, `capture.rs`,
  `capture_windows.rs`, `wayland.rs`; test names in `tests/video.rs`
- `native/src/`: `sounds.rs`, `share_sound.rs`, `stage.rs`, `effects.rs`,
  `play.rs` (media-related parts), and the media paths of `net.rs` that feed
  them (`voice_event`, `decode_on_a_thread`, `share_on_a_thread`,
  `play_sound`, `Cmd::SetVolume`)
- Third-party code where a finding depends on it: OpenH264's SPS parser
  (`openh264-sys2-0.9.10/upstream/codec/decoder/core/src/au_parser.cpp`),
  symphonia 0.5.5 (`symphonia-format-isomp4` `atoms/stsd.rs`,
  `symphonia-codec-pcm`, `symphonia-core` `audio.rs`), str0m 0.25 `Mid`.

Not run: `cargo test -p schatter-audio` fails in this container at a
`pkg-config` build script (the system sound libraries of `native/README.md`
are missing), so the crate tests were not run. `cargo fetch --locked` was
used to read dependency sources; `cargo update` was not run. One finding
(R13-1) was confirmed with a throwaway program outside the repository.

## 2. Findings

| ID | Sev. | Where | In short |
|----|------|-------|----------|
| R13-1 | high | `native/src/sounds.rs:90` | A soundboard file (MP4, `lpcm` v2) makes symphonia allocate up to tens of GB up front: the process aborts; `catch_unwind` does not catch it |
| R13-2 | medium | `native/crates/video/src/capture.rs:222`, `capture_windows.rs:155` | A saved window/monitor that is not found shares the **whole screen** instead |
| R13-3 | medium | `native/src/net.rs:2967`, `:3331` | "4 decode threads at most" is not held: ended tracks' threads keep decoding their queue while new ones start |
| R13-4 | medium | `native/src/net.rs:3032`, `crates/audio/src/mixer.rs:133` | Every Opus packet is decoded on the single `net` thread, with no rate limit: one server can starve every connection |
| R13-5 | medium | `crates/audio/src/mixer.rs:274-287`, `:157-166` | Per-track gains are never forgotten; after 256 a person's volume (e.g. muted to 0) is silently not applied, and a reused track id inherits someone else's gain |
| R13-6 | low | `crates/video/src/capture.rs:353-357`, `capture_windows.rs:226` | "Share a window" copies the screen rectangle: whatever lies over the window is sent too |
| R13-7 | low | `crates/video/src/wayland.rs:131-150`, `:113-120` | A Wayland share whose stream ends or is revoked keeps sending its last picture; a failed `pipewire` spawn leaks the portal session and its thread |
| R13-8 | low | `native/src/share_sound.rs:70-141` | A failed start leaves the null sink loaded and `share-links` running for the life of the process, relinking every program into it |
| R13-9 | low | `crates/audio/src/devices.rs:250-256`, `:306-316` | A sound card thread that does not answer in 3 s is never joined: one leaked thread per call while the sound server hangs |
| R13-10 | info | `crates/video/src/nal.rs:142` | The SPS parser's list of "high" profiles differs from OpenH264's; bounded by OpenH264's own limits and the post-decode size check |
| R13-11 | info | `crates/audio/src/devices.rs:749`, `mixer.rs:183-251` | Real-time callbacks allocate (capture: a `Vec` every 20 ms) and take mutexes (output) |
| R13-12 | info | `docs/ARCHITECTURE.md` "Threads" | Thread list is incomplete for the audio crate |
| R13-13 | info | `crates/video/src/capture_windows.rs:120`, `:189` | `HWND` kept as `u32` and zero-extended back |

Counts: high 1, medium 4, low 4, info 4.

---

### R13-1 — soundboard decode bomb aborts the client (high)

- **Where:** `native/src/sounds.rs:90-106` (`get_codecs().make(&track.codec_params, …)`),
  reached from `native/src/net.rs:2131` (`play_sound` → `spawn_blocking(sounds::decode)`).
  Cause in the dependency: `symphonia-format-isomp4-0.5.5/src/atoms/stsd.rs:443,455`
  takes `lpcm_frames_per_packet` (a `u32` from the file) as
  `max_frames_per_packet`; `symphonia-codec-pcm-0.5.5/src/lib.rs:376,444`
  allocates a buffer of that many frames × channels when the decoder is made
  (`symphonia-core-0.5.5/src/audio.rs:307`: `vec![S::MID; n_samples]`).
- **Rule:** "nothing a server, a network or a file sends may panic, hang or
  grow without end"; "what arrives from a server, as a frame or as media,
  ends a call or a connection at worst"; ARCHITECTURE: sounds are "decoded
  … inside a guard that turns a decoder's panic into 'not a sound'".
- **Scenario:** a member (any role with sound slots) or a hostile server
  puts a few-hundred-byte MP4 on the soundboard: one `lpcm` sample entry,
  version 2, `num_channels = 2`, 64-bit float, `lpcm_frames_per_packet =
  0xFFFFFFFF`. Anyone on the native client who presses that pad: the file
  passes the 5 MB check, the container parses, `make` asks for
  2³² × 2 × 8 B = 64 GiB, and the allocation fails. A failed allocation is
  `handle_alloc_error` → **abort**, which `catch_unwind` (`sounds.rs:33`)
  does not see. With `u8` samples (`S::MID = 128`) the buffer is written
  and the process is OOM-killed instead. The whole program ends: every
  server, the call, unsent drafts.
- **Verified:** a standalone program on symphonia 0.5.5 with the same
  features, building `CodecParameters` as `stsd.rs` does
  (`PCM_F64LE`, 2 channels, `max_frames_per_packet = u32::MAX`) inside
  `catch_unwind`, printed `memory allocation of 68719476720 bytes failed`
  and exited with SIGABRT (134) on a 15 GB machine, with and without a
  `ulimit -v`. The container half (that `stsd` v2 passes the value through)
  is from reading `stsd.rs:428-457`; a whole MP4 was not built.
- **Known gaps?** no.
- **Fix:** before `make`, refuse codec parameters that would allocate
  beyond the sound's own end: e.g. require
  `max_frames_per_packet.unwrap_or(0) <= 1 << 16` (and `channels ≤ 8`), or
  overwrite it with a sane value for PCM codecs. Better still, drop
  `isomp4` `lpcm` (no browser records it) or decode in a child process with
  a memory limit. Also cap `decoded.capacity()` before
  `SampleBuffer::new` (`sounds.rs:106`), which is the same size again in
  `f32`.
- **Test:** in `sounds.rs` tests, a hand-built MP4 (`ftyp`, `moov/trak/…/stsd`
  with an `lpcm` v2 entry, frames per packet `u32::MAX`) gives `Err`, and
  the test process survives; add the file to whatever fuzz corpus covers
  `sounds::decode`.

### R13-2 — missing share target falls back to the whole screen (medium)

- **Where:** `native/crates/video/src/capture.rs:211-222` and
  `capture_windows.rs:150-156` (`aim`: `.unwrap_or(Target::Screen)`);
  the target is the stored setting `prefs.share_target`
  (`native/src/store.rs:102`, `native/src/ui.rs:1855`), applied at
  `native/src/net.rs:3441`.
- **Rule:** ARCHITECTURE, "The screen is the person's"; and the code's own
  intent at `capture.rs:278-279` ("The window is gone: the whole screen is
  not shown in its place").
- **Scenario:** the person once chose `window:<id>` or `monitor:2`. Later
  (after a restart, after closing that window, after unplugging a monitor,
  or when the window is past the first 64 of `_NET_CLIENT_LIST` —
  `capture.rs:108`; monitors are only listed when there are two or more —
  `capture.rs:79`) they press "share". `targets()` does not list the key,
  `aim` silently picks `Target::Screen`, and every monitor is sent to the
  viewers. Also, X11/Win32 window ids are reused: a stored `window:<id>`
  can name a different window in a later session (the title is not
  compared).
- **Known gaps?** no.
- **Fix:** `aim` returns `Result`; a key that is not found (or whose title
  no longer matches) fails the share with "what was chosen is not there"
  — the same as `measure` does for a window that vanishes mid-share.
  Store the chosen window for the session only, not in `settings.json`.
- **Test:** unit test of `aim` on a fake target list: `window:999` not
  present → `Err`, never `Target::Screen`; `monitor:2` with one monitor →
  `Err`.

### R13-3 — decode threads are not held to four (medium)

- **Where:** `native/src/net.rs:2962-2975` (count is of tracks *in*
  `call.tracks`), `:3005-3010` (ending a track only drops the sender),
  `:3323-3360` (the thread drains what is queued, up to 8 frames of up to
  4 MB, and decodes each even though `live` is false).
- **Rule:** ARCHITECTURE "Threads: … a `decode` thread per watched screen
  (4 at most)"; CLAUDE.md "starts no more threads, queues or pictures than
  'The native client' names".
- **Scenario:** a hostile server alternates `voice_offer`s that add a
  screen video track and stop it (the core takes up to 512 tracks per
  connection, `core/src/voice.rs:42`), and sends 8 large IDR frames on
  each just before stopping. Each ended track's thread keeps running for
  8 full decodes (each a 4096×4096 picture, a 64 MB BGRA buffer, plus
  OpenH264's own buffers), while a new thread is started for the next
  track because the ended one no longer counts. Threads and memory grow
  with the churn rate instead of stopping at four.
- **Known gaps?** no.
- **Fix:** count live decoder threads with a shared counter (decremented
  by a guard when the thread returns) and start none beyond four; in the
  loop, `if !live.load() { break }` before each decode so an ended track's
  queue is dropped, not decoded.
- **Test:** in `net.rs` tests (or a unit test of `decode_on_a_thread`
  with a counter), end and start a video track 50 times with 8 queued
  frames each; assert no more than 4 decode threads exist at any time.

### R13-4 — Opus decoding on the `net` thread without a rate limit (medium)

- **Where:** `native/src/net.rs:3025-3033` calls `Mixer::push`
  (`native/crates/audio/src/mixer.rs:133-154`), which decodes (twice when
  `contiguous` is false: FEC then the packet) synchronously; `net` is one
  `current_thread` runtime for every server (`net.rs:621-636`).
- **Rule:** "nothing a server … sends may panic, hang or grow without end";
  ARCHITECTURE "One thread owns the connections … it never waits".
- **Scenario:** a hostile server (its SFU) sends RTP Opus packets of 120 ms
  at high bit rate (≤ 4000 B each, `MAX_PACKET_BYTES`) on 64 tracks as
  fast as the link allows, every other one out of order (so FEC decoding
  runs too). The queues stay at 200 ms, but the CPU work is per packet:
  the one `net` thread spends its time in libopus, and the other servers'
  sessions, the window's updates and reconnect timers fall behind. Only
  `CALL_QUEUE` (512) bounds the backlog; nothing bounds the rate.
- **Known gaps?** no.
- **Fix:** per source, accept at most the packets its duration allows
  (e.g. ≤ 1.5 × real time of decoded audio per second, as a token bucket
  in `Source`), and drop the FEC decode when the queue already holds more
  than `QUEUE_START`. Or move decoding to the sound thread's side (a
  bounded per-source packet queue, decoded by a `mix-decode` thread).
- **Test:** in `mixer.rs` tests: push 10 s worth of 120 ms packets for one
  source within 100 ms; assert the number of decodes (counted in a test
  hook) is ≤ what 100 ms × 1.5 allows.

### R13-5 — gains are never forgotten (medium)

- **Where:** `native/crates/audio/src/mixer.rs:274-287` (`set_gain`: kept
  until set back to 1; at most 256 entries, further ones ignored),
  `:157-166` (`remove`/`clear` leave `gains` alone); gains are set per
  track at `native/src/net.rs:2978-2990` only when the user *has* a volume.
- **Rule:** "Give everything an end … and anything a member can add to";
  "Do not pass on what would mislead".
- **Scenario A (cap):** the person set someone's volume to 0. Each new
  track of that person adds a gain entry keyed by the hash of its mid;
  ended tracks never remove theirs, across calls too (one `Mixer` lives as
  long as `net`). A hostile server issues fresh mids for that person's
  voice (512 per connection, `core/src/voice.rs:42`); after 256 the next
  `set_gain` is dropped and the muted person is played at full volume. An
  honest server reaches the same state over a long session.
- **Scenario B (reuse):** a mid that once carried a muted (or doubled)
  person is later used for someone without a volume; no `set_gain` is
  made for them, so they inherit the stale 0 or 2. str0m picks random
  mids, so this is rare with an honest server, deliberate with a hostile
  one.
- **Known gaps?** no.
- **Fix:** `Mixer::remove` and `clear` also remove the gain; set the gain
  for every new track (1.0 when the user has none); evict instead of
  refusing when the map is full (it can be bounded by live sources).
- **Test:** in `mixer.rs`: `set_gain(k, 0.0)`, `remove(k)`, push to `k`
  → played at 1.0; 300 tracks with gain 0 added and removed, then a new
  one with gain 0 → silent.

### R13-6 — window sharing captures what lies over the window (low)

- **Where:** `native/crates/video/src/capture.rs:353-357` (`GetImage` on
  the **root** window over the window's rectangle);
  `capture_windows.rs:226` (`BitBlt` from the screen DC).
- **Rule:** ARCHITECTURE "The screen is the person's"; "what is shared".
- **Scenario:** the person shares one window; a notification, a password
  manager pop-up or another window is moved over it — viewers see it,
  although only the window was chosen. (Browsers capture a window's own
  content: XComposite/`PrintWindow`/WGC.)
- **Known gaps?** no. (Could be documented as a known limit instead.)
- **Fix:** X11: `GetImage` on the window itself with Composite redirect
  (`xcomposite` NameWindowPixmap); Windows: `PrintWindow(PW_RENDERFULLCONTENT)`
  or Windows.Graphics.Capture. Until then, say in the share dialog that a
  window is shared as the part of the screen it covers.
- **Test:** `tests/video.rs` (X11 under Xvfb): share window A, map window
  B over it, assert the captured picture has A's colour, not B's.

### R13-7 — Wayland: frozen share after the stream ends; leaked portal session (low)

- **Where:** `native/crates/video/src/wayland.rs:131-150` (`grab` returns
  the last picture for ever; no `state_changed` listener on the stream,
  `failed` is only set if `stream()` returns `Err`), `:113-120` (if the
  `pipewire` thread cannot be spawned, `start` returns `Err` and the
  `portal` thread's `stop` is never set: the session and its thread stay).
- **Rule:** "nothing … may hang"; the person's screen.
- **Scenario:** the person ends the share from the desktop's own indicator
  (or the compositor drops the stream): Schatter goes on sending the last
  picture at the chosen frame rate and still shows "sharing". On thread
  exhaustion, the portal session (with the desktop's "being shared" mark)
  outlives the attempt.
- **Known gaps?** no.
- **Fix:** listen to `state_changed`; on `Error`/`Unconnected` set
  `failed`; clear `latest` once read and fail when no new buffer came for
  a few seconds; set `stop` on every error path in `start` (a guard).
- **Test:** `tests/portal.rs` is manual; add a unit test of a `Portal`
  whose stream sends one picture and stops → `grab` errors after the
  timeout.

### R13-8 — Linux share sound: failure paths leave the sink and a thread (low)

- **Where:** `native/src/share_sound.rs:70-141`. After `load-module`
  succeeds, an error from spawning `share-links` (`:102`), from `parec`
  (`:116`), from `stdout.take()` (`:117`) or from spawning `share-sound`
  (`:141`) returns before a `ShareSound` exists, so `Drop` (unload, stop)
  never runs; the `share-links` thread, if started, holds the only clone
  of `stop` and loops for the life of the process; a spawned `parec`
  child is not killed.
- **Rule:** "starts no more threads … than 'The native client' names".
- **Scenario:** `parec` missing (common: PipeWire without `pulseaudio-utils`):
  every share attempt leaves another `share-links` thread linking every
  program's output into `schatter_share` every two seconds, until exit.
- **Known gaps?** no.
- **Fix:** construct `ShareSound` (with `stop` and `reader: None`) right
  after `load-module`, and fill it in, so any `?` drops it; or check for
  `parec`/`pw-link`/`pw-dump` before loading the module.
- **Test:** with `PATH` lacking `parec`, `ShareSound::start` errs, and no
  `share-links` thread and no `schatter_share` module remain (ignored
  test, needs PipeWire, like the existing one).

### R13-9 — unanswered sound card thread is never joined (low)

- **Where:** `native/crates/audio/src/devices.rs:250-256` (thread kept
  only if it answered within `OPEN_WAIT`), `:306-316` (`Drop` joins only
  kept threads).
- **Rule:** thread count named in ARCHITECTURE ("the sound card's").
- **Scenario:** a sound server that hangs on open: every join of a call
  (`Devices::open`) and every tone outside a call (`open_playback`) leaves
  one more `schatter-audio-card` thread blocked in the driver. Local
  cause, not a server's; no end on the number.
- **Known gaps?** no.
- **Fix:** keep a process-wide count of card threads still opening and
  open no new one while one is stuck (report "the sound card does not
  answer").
- **Test:** a `Backend` test hook whose open blocks; open/drop 10 times;
  at most one card thread exists.

### R13-10 — SPS profile list differs from OpenH264's (info)

- **Where:** `native/crates/video/src/nal.rs:139-143`. OpenH264 reads
  `chroma_format_idc` etc. only for profiles 83, 86, 100, 110, 122, 244,
  44 (`au_parser.cpp:988-991`); `nal.rs` also does so for 118, 128, 134,
  135, 138, 139. For those six the two parsers read the size from
  different bits, so the 4096 check in `sps_size` is not OpenH264's view.
- **Why only info:** OpenH264 refuses widths/heights above
  `MAX_MB_SIZE`/level 5.2 limits itself (`au_parser.cpp:1074-1106`), and
  `codec.rs` refuses any decoded picture above 4096 before converting it.
- **Fix:** refuse those six profiles outright (they are MVC/SVC; a screen
  is never one), so the check and the decoder agree.
- **Test:** `nal.rs` test: an SPS of profile 118 is refused.

### R13-11 — real-time threads allocate and lock (info)

- `devices.rs:749`: the cpal input callback makes a new
  `Vec::with_capacity(FRAME)` every 20 ms (could recycle via a return
  channel). `mixer.rs:183-251`: the output callback takes up to six
  mutexes; `Mixer::source` (`:399-424`) holds `sources` while locking
  every queue during stale eviction, which the sound card thread then
  waits for. `mixer.rs:247`: `reference` grows by `push_back` (bounded,
  amortised). None comes from a server's data in amount; noted against
  the doc comment "allocates nothing" (`mixer.rs:169-171`), which holds
  for `mix` only once `reference` has reached capacity.

### R13-12 — thread list in ARCHITECTURE is incomplete (info)

"Threads" names "the sound card's"; the audio crate starts
`schatter-audio-drain`, `schatter-audio-capture`, `schatter-audio-card`
(`devices.rs:181,224,235`) and `schatter-audio-names` (`devices.rs:873`),
plus cpal's own callback threads. Not a flaw of bounds (each is one per
`Devices`), but the list is what CLAUDE.md holds `native/` to.

### R13-13 — `HWND` as `u32` (info)

`capture_windows.rs:120` stores `hwnd as usize as u32`, `:189` turns it
back with zero extension. Win32 handles are 32-bit significant but
*sign*-extended, so a handle with bit 31 set would come back wrong and
`GetWindowRect` would fail ("window gone") — or name another window.
Store `isize`/`i32` and sign-extend.

## 3. unsafe / FFI inventory

| Where | What | Assessment |
|-------|------|------------|
| `crates/video/src/capture_windows.rs:81-99` | `EnumDisplayMonitors` callback casts `LPARAM` to `&mut Vec<RECT>` | Sound: the vector outlives the synchronous call; push capped at 16. A panic in the callback (allocation) would unwind across `extern "system"` → abort. |
| `capture_windows.rs:105-131` | `EnumWindows` callback, `GetWindowTextW` into a 128-u16 buffer | Sound: `n ≤ 127`, slice in bounds; cap 64. Same unwind note. HWND truncation: R13-13. |
| `capture_windows.rs:164-171` | `GetSystemMetrics` | Sound. |
| `capture_windows.rs:187-190` | `GetWindowRect` on a stored id | Sound (a stale handle fails); may name a reused handle (R13-2). |
| `capture_windows.rs:218-261` | GDI: `GetDC`/`CreateCompatibleDC`/`CreateCompatibleBitmap`/`BitBlt`/`DrawIconEx`/`GetDIBits` | Buffer `w*h*4` matches the 32-bit top-down `BITMAPINFO` of `w×h`; all handles released on every path after `GetDC`; null bitmap/DC make `BitBlt`/`GetDIBits` fail → `Err`. Sound. Never run by its author (file header). |
| `crates/video/tests/video.rs:788-871` | test window | Test only. |
| FFI without `unsafe` here | libopus (`opus` crate), OpenH264 (`openh264` crate, C++), AEC3 (Rust port), PipeWire (`pipewire` crate), cpal (ALSA/WASAPI), symphonia (Rust) | OpenH264 sees only SPS/PPS/slices after `nal.rs` (R13-10); a memory-safety bug in OpenH264 is not contained (no process isolation) — noted, not a finding. AEC3 is wrapped in `catch_unwind` (`echo.rs`). |

No `unsafe` in `mixer.rs`, `devices.rs`, `codec.rs`, `nal.rs`,
`wayland.rs`, `capture.rs`, `sounds.rs`, `share_sound.rs`, `stage.rs`,
`effects.rs`, `play.rs`.

## 4. Missing tests

- `sounds::decode` with container headers that claim huge packets
  (R13-1); there is only a truncated/damaged WAV test
  (`sounds.rs` `what_is_no_sound_is_refused_and_nothing_panics`).
- `Capturer::aim` with a target that is not there (R13-2).
- Decode-thread bound under track churn (R13-3); `decode_on_a_thread`
  has no test of its own.
- Rate of Opus decoding per source (R13-4).
- Gains across `remove`/`clear` and past 256 entries (R13-5).
- Wayland stream ending / revoked (R13-7); share sound start failure
  (R13-8).
- `core/tests/hostile.rs`-style test for the native media path as a
  whole: a fake call that sends malformed/oversized Opus and H.264 and
  asserts thread count and memory stay inside the documented ends.

## 5. Checked and upheld

- **Opus from the network** (`mixer.rs`, `codec.rs`): empty, > 4000 B
  and > 120 ms packets refused before libopus (`packet_samples`); decode
  buffer fixed at 5760×2; queue capacity pre-sized so it never grows;
  ≤ 200 ms per source, cut to 100 ms; ≤ 64 sources with stale eviction
  (decoder made outside the lock); non-finite samples become 0, clamp to
  ±1; channel count is not trusted (always decoded as stereo).
- **Mixer arithmetic:** gains clamped to 0..2 (NaN → 1); soft knee keeps
  the sum of 64 × 2 within ±1 and maps NaN/∞ to 0; clips ≤ 16, ≤ 2 s,
  finite-checked; local sound ≤ 10 s; reference ≤ 300 ms; no index or
  unchecked arithmetic on packet data.
- **Devices:** odd device rates/channels refused (`sane`); resamplers
  bounded (≤ 6 steps per sample); a capture queue of 16 with `try_send`;
  a missing or failed device makes `Status::Missing` and the timer drains
  the mixer; driver panics during open caught; `lock` survives poisoning.
- **AEC3:** created and dropped on the capture thread; errors and panics
  turn it off for the call; output finite-checked.
- **H.264 from the network** (`codec.rs`, `nal.rs`): frames > 4 MB
  refused; only SPS/PPS/slices passed; data partitioning and mixed IDR
  refused; SPS size checked before OpenH264 sees it (Exp-Golomb capped at
  31 zeros, POC cycle ≤ 255, scaling lists bounded); dimensions checked
  again after decode; `i420_to_bgra_as` checks strides and plane lengths
  with checked arithmetic; no slice before a keyframe; per-decoder queue
  of 8 with `try_send`, lost frame → keyframe request ≤ 1/s.
- **Stage:** ≤ 8 screens; a picture whose size does not match its bytes
  is not shown; `live` is checked under the lock so an ended screen does
  not come back.
- **Unrequested screen slots** are handed back and nothing is captured
  (`net.rs` `ScreenReady` when `!want_share`).
- **Wayland:** portal with `PersistMode::DoNot`, the person chooses;
  PipeWire frames held to ≤ 4096², a known 32-bit layout, stride ≥ row,
  and offset/size inside the mapped buffer (checked `get`), newest only.
- **X11:** odd visuals refused; image length checked; cursor ≤ 256²
  with length check; region clamped to the screen.
- **Soundboard size:** ≤ 5 MB fetched (`http::Limits`) or read
  (`metadata` check), ≤ 30 s kept, rate/channels clamped, resample
  bounded; a decoder *panic* is caught (an allocation abort is not:
  R13-1); 16 decoded kept.
- **Windows loopback:** rate/channels checked, ≤ 1 s pending, finite
  check (`stereo48.rs`).
- **`effects.rs`, `play.rs`:** draw only this program's own marks (≤ 48
  layers, finite checks) and game shapes; no server media passes here.

## 6. Open questions

1. R13-1: is a whole-MP4 reproduction wanted before the fix? Only the
   decoder half was run; the `stsd` path was read.
2. Should a "window" share on X11/Windows be documented as "the part of
   the screen the window covers" (R13-6) rather than changed?
3. Should Opus decoding leave the `net` thread altogether (R13-4), or is a
   per-source rate limit enough?
4. R13-12: should the ARCHITECTURE thread list name the audio crate's
   threads one by one, as it does for sharing?
