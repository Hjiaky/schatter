# Verify 01: R13-1, the soundboard file that aborts the native client

Verifier for `docs/review/13-native-media.md` R13-1 (README "Fix first" #1).
Adversarial: the aim was to prove it wrong. It holds, with one correction
(who can put the file on a server's board) and sharper preconditions.
Reproduction: `verify/01-soundboard/` (see its README). Nothing was fixed;
a trial fix was applied locally, tested and reverted.

Environment: Linux x86-64, 4 CPUs, 15 GiB RAM, no swap,
`vm.overcommit_memory = 0` (the default heuristic), glibc malloc, Rust's
default allocator. The native client was built from this tree with
`--locked` after installing the libraries of `native/README.md` with
apt-get (it built; `native/Cargo.lock` is unchanged). Chromium 158 from
the container's Playwright.

## Verdicts

| # | Question | Verdict |
|---|----------|---------|
| 1 | A real MP4 through native's own code aborts | **CONFIRMED** |
| 2 | The file reaches a native client | **CONFIRMED** from a hostile server or an **admin**; **REFUTED** for a plain member |
| 3 | Web client / desktop app | Not affected: Chromium refuses the file, the page lives |

### 1. The MP4 path: CONFIRMED

`make_mp4.py` writes a 558-byte, well-formed ISO BMFF (`ftyp M4A`, `moov`
with `mvhd`, `trak/tkhd`, `mdia/mdhd/hdlr soun`, `minf/smhd/stbl` with
`stsd`, `stts`, `stco`, `stsc`, `stsz`, then `mdat` with one frame).
`ffprobe` reads it as `pcm_f64le (lpcm), 48000 Hz, 2 channels`; FFmpeg
decodes the control without a warning. The only sample entry is `lpcm`,
version 2, `constLPCMFramesPerAudioPacket = 0xFFFFFFFF`.

Run through the native client's own code, unmodified:

- **In the native test binary** (`native/src/sounds.rs`, ignored test, run
  with `--include-ignored`): the control `lpcm-v2-fpp-1.mp4` decodes to
  `Ok`; the bomb prints `memory allocation of 68719476720 bytes failed` and
  the process ends with SIGABRT (exit 134). `catch_unwind` in
  `sounds::decode` does not see it.
- **The probe** (`verify/01-soundboard/probe`, `native/src/sounds.rs` by
  `#[path]`, symphonia 0.5.5 and opus 0.4.0 from native's lock): same
  result. Backtrace: `CodecRegistry::make` → `PcmDecoder::try_new` →
  `AudioBuffer<f64>::new` → `handle_alloc_error` → abort. The container
  half the first reviewer only read (`stsd.rs:428-457` passing
  `lpcm_frames_per_packet` through as `max_frames_per_packet`) is real.

Variants (`make_mp4.py --channels/--bits/--flags/--fpp`), all through the
probe:

| Sample entry | Asks for | Result here |
|---|---|---|
| f64, 2 ch, fpp 2^32-1 | 64 GiB (`AudioBuffer<f64>`) | abort at once, RSS 37 MiB |
| s16, 2 ch | 16 GiB (`AudioBuffer<i16>`) | abort at once |
| u8, 1 ch | 4 GiB, **written** (`S::MID` = 128), then 16 GiB `SampleBuffer<f32>` at `sounds.rs:106` | 4 GiB resident for 3 s, then abort |
| u8, 2 ch | 8 GiB written, then 32 GiB | 8 GiB resident for 6 s, then abort |
| u8, 26 ch | 104 GiB | abort at once |
| f64, 26 ch | 832 GiB | abort at once |
| f64, 31-32 ch | — | `Err("not a sound")` (symphonia refuses the channel mask) |
| f32, 2 ch, fpp 2^20 or 2^26 | 8-512 MiB, zeroed lazily | `Ok`, no harm |
| any, fpp 1 (control) | — | `Ok` |

**Preconditions, corrected:**

- **64-bit only.** On 32-bit targets `AudioBuffer::new` asserts
  `n_samples <= usize::MAX / size_of::<S>()`, or `Vec` panics with
  "capacity overflow": a panic, caught, "not a sound". (Read, not run;
  native ships no 32-bit target.)
- **The allocation has to fail.** Zero-valued sample types (f32, f64, i16,
  i32…) are allocated with `calloc` and not touched, so the abort needs a
  request larger than the allocator/kernel grants:
  - Linux `overcommit_memory = 0` (default): a single mapping larger than
    RAM + swap is refused. f64 × 2 ch (64 GiB) aborts any desktop with less
    than that; f64 × 26 ch (832 GiB) aborts practically every machine.
  - Linux `overcommit_memory = 1`: zero-valued buffers would be granted
    lazily and nothing would break — **except** u8 (`MID = 128`), which
    `vec![128; n]` writes: u8 × 26 ch writes 104 GiB and the OOM killer
    ends the client (or, earlier, the machine thrashes). Not run here: the
    sandbox would not let me change `vm.overcommit_memory`; this line is
    from the allocator's behaviour.
  - Mode 2 (strict): refused, abort.
  - Windows (commit limit) and macOS: not run. Windows refuses commit
    beyond RAM + page file, so the large f64 forms abort; macOS grants
    large virtual allocations, so expect u8 × 26 to be killed for memory
    rather than to abort. Either way the process ends.
  - So a file author picks f64 × 26 ch (instant abort wherever overcommit
    is not "always") or u8 × 26 ch (abort or OOM kill everywhere). There
    is no common 64-bit configuration that survives both.
- **Who decodes, and when.** Pressing the pad in a call
  (`net.rs:2131`, `spawn_blocking(sounds::decode)`); the abort ends the
  whole process (every server, the call, drafts) regardless of the thread.
  Also `store.rs:519` (adding an own sound from a local file) and
  `ui/soundboard.rs:511` (an admin on native adding a file to a server's
  board — native decodes before uploading, so an admin on native kills
  only themselves). Nothing decodes a server's sound unasked: no prefetch.

### 2. Reaching a native client: CONFIRMED (admin or hostile server), REFUTED for members

- **Upload.** `ClientMsg::SoundAdd` (`server/src/ws.rs:1023`) is
  `require(&me, Role::Admin)`; `SoundUpdate` changes only name, colour and
  role. The existing protocol test (`the_soundboard_gives_each_role_its_sounds`)
  shows a member gets `forbidden`. The "sound slots" per role
  (`SoundSlots`, owner-set) count **own sounds, which stay on the member's
  device** (`client/src/locales/en/people.ts`: "Your own sounds stay in
  this browser"; native `store.rs` `add_own_sound`); they are never sent to
  anyone. A member's own sound reaches others only as Opus in the voice
  mix. So R13-1's "a member (any role with sound slots)" is **wrong**: on
  an honest server it takes an **admin** (or the owner).
- **Check on the server.** `check_sound_file` → `check_inline_file` with
  `media::audio`: base64 that decodes, at most `MAX_AVATAR_LEN` (256 KiB),
  and the first bytes match a magic (`....ftyp` → `audio/mp4`). Nothing is
  parsed, decoded or transcoded (the existing test stores `"OggS a horn"`).
  The bomb is 558 bytes and starts with `ftyp`.
- **Store and fetch.** `db.add_sound` keeps the bytes in `avatars`; the
  member is told the hash in `ready.soundboard` if the sound's role is
  theirs or lower; `GET /api/file/{hash}` serves the bytes as `audio/mp4`.
  Native fetches it with a 5 MB / 30 s limit (`net.rs:2100-2113`) and
  decodes. **Run end to end:** the ignored test
  `server/tests/protocol.rs::a_sound_that_asks_for_64_gib_reaches_a_member`
  has the owner add the bomb for role `member`; Mia is told of it, fetches
  it, gets `audio/mp4` and the identical 558 bytes; those served bytes,
  written out (`R13_1_OUT`) and given to the probe, abort it the same way.
- **Hostile server.** Needs nothing: native fetches whatever
  `/api/file/{hash}` returns up to 5 MB and decodes it. Any server the
  person joined and presses a pad on can end the client.

### 3. Web client and desktop app: not affected

`client/src/lib/voice.svelte.ts:787` decodes with
`AudioContext.decodeAudioData`. In Chromium 158 (the engine of the
Electron app too; `verify/01-soundboard/browser.mjs`): the bomb, the s16,
u8 × 26 and f64 × 26 forms are all refused with `EncodingError: Unable to
decode audio data`, the page lives. Control: the same file as f32 with one
frame per packet decodes (`2 ch, 1 frame`), and FFmpeg's own `fl32` MOV
decodes, so the file reaches Chromium's MP4 demuxer and is refused on its
merits. Firefox and Safari were not tried.

## Corrected severity

**High**, as R13-1 said, on the protocol's own terms ("what arrives from a
server … ends a call or a connection at worst"): one 558-byte file ends the
whole native process, on every 64-bit desktop configuration, by one press
of a pad. Narrowed: on an honest server only an **admin** can place it (an
admin is trusted with much, but not with crashing members' programs), and
every hostile or compromised server can. Not wormable, nothing beyond
denial of service, no memory corruption (the allocator aborts cleanly).
The web client and Electron app are unaffected.

## Minimal fix

In `native/src/sounds.rs`, before `get_codecs().make(...)` (line 90):

```rust
// The decoder allocates max_frames_per_packet × channels samples up front.
if track.codec_params.max_frames_per_packet.is_some_and(|n| n > 1 << 18) {
    return Err("a kind of sound that cannot be played".into());
}
```

2^18 frames is above every honest value symphonia 0.5.5 produces (FLAC's
`block_len_max` ≤ 65535; WAV/AIFF PCM 1152, ADPCM blocks ≤ ~131k frames;
other codecs' own fixed maxima) and bounds the up-front buffer to
2^18 × 26 ch × 8 B = 52 MiB (and the same again in `f32` for
`SampleBuffer::new(decoded.capacity())` at `sounds.rs:106`, whose capacity
is the same number). Applied locally, all three `sounds::` tests pass,
the R13-1 test included; reverted. `channels` is already ≤ 26 by
symphonia's mask, and `sounds.rs` clamps its own count to 8 only for
the mix, so no second check is needed.

Defence in depth, not a substitute (a hostile server skips it): the server
could refuse an MP4 whose `stsd` holds `lpcm`/`ipcm`/`fpcm` (no browser
records it, and Chromium cannot play the hostile forms anyway). Upstream:
symphonia should not trust `lpcm_frames_per_packet` (report against
`symphonia-format-isomp4` `atoms/stsd.rs`). Also correct
`docs/ARCHITECTURE.md` → "Sounds of the soundboard": the guard turns a
decoder's *panic* into "not a sound", not an allocation failure.

## Guarding tests

- `native/src/sounds.rs`:
  `a_sound_that_asks_for_64_gib_is_refused_and_nothing_aborts`, now
  `#[ignore = "open: R13-1"]`; un-ignore with the fix. It runs the decode in
  a child copy of the test binary, so a regression fails one test with the
  child's abort message instead of killing the suite. Add the u8 × 26 form
  to it once fixed (it costs memory before the abort on an unfixed tree,
  which is why it is not there now).
- `server/tests/protocol.rs`:
  `a_sound_that_asks_for_64_gib_reaches_a_member` (ignored) documents the
  path; it asserts what the server does today and should become a refusal
  only if the server-side check above is adopted.
- Per CLAUDE.md, a line for an `lpcm` sample entry in whatever fuzz corpus
  covers `sounds::decode`.
