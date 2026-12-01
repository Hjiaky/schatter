# Verify 08: native memory bounds

Verifier 8 of 8. Findings: R15-1 (README "Fix first" #3, native half),
R12-6 and R13-5. I tried to refute each one. **All three are confirmed
end to end**, with measured numbers. Nothing was fixed.

**Build.** `native/` builds here once the libraries in `native/README.md`
are installed with `apt-get`. For the window I also installed `xvfb`,
`openbox` and `mesa-vulkan-drivers`. I did not run `cargo update`, and
`native/Cargo.lock` is unchanged. The program ran in a real window on Xvfb
(lavapipe Vulkan), against a real `schatter-server`.

| Finding | Verdict | Measured | Severity (was → now) | Guarding test |
|---|---|---|---|---|
| R15-1 picture cache by count | **CONFIRMED**, with corrections | 320 thumbnails: RSS 93 → 1151 MB. 480 thumbnails with one message a second: 1914 refetches in 30 s (~64/s) with no end | high → **high** | `native/tests/verify_memory.rs` (`./verify_memory.sh`) |
| R12-6 downloads unbounded | **CONFIRMED** | 3 downloads held 6036 MB at once; cap 2047 MB each, taken from the server's `limits.upload` | medium → **medium** | `native/src/net.rs` `verify_08::r12_6_…` |
| R13-5 mixer gains never forgotten | **CONFIRMED** (crate level) | A removed id reused: heard at 0 instead of 0.21 RMS. After 256 muted tracks, a muted one is heard at 0.21 RMS | medium → **medium** | `native/crates/audio/src/mixer.rs` `r13_5_…` |

The tests that show each defect are `#[ignore = "open: R…"]` and fail
today. Each passes once the defect is fixed. The control tests pass.

---

## R15-1: the picture cache counts pictures, not bytes. CONFIRMED (high)

### How it was reproduced

`native/tests/verify_memory.rs`, run by `native/verify_memory.sh`:

1. A real server. Eight members made of the core post files into
   `#general`. Each file is a few bytes of its own, and its thumbnail is a
   960 × 960 one-colour PNG with one pixel changed (≈ 4 kB). Everything is
   within what the server accepts: thumbnails ≤ 64 KB `image/*`, and 10
   files a message.
2. The server is restarted on the same data, in one of two forms: as it is
   run directly (default per-address limits) or with them off (as behind a
   reverse proxy, where `per_ip_rate()` is `None`).
3. The real binary (`schatter-native --trace`) joins with an invite and
   opens `#general`. It talks to the server through a proxy in the test
   that counts `GET /f/<hash>/thumb?k=…` requests. RSS comes from
   `/proc/<pid>/status`.
4. First 20 s quiet. Then 30 s with the owner sending one text message a
   second.

### Results

| Case | Thumbnails | Thumb GETs, quiet 20 s | Thumb GETs, busy 30 s | RSS before → peak |
|---|---|---|---|---|
| control, no limits | 320 | 256 | **0** | 93 → **1151 MB** |
| > 400, no limits (reverse proxy) | 480 | 256 | **1914** (≈ 64/s, steady) | 94 → 857 MB (≈ 275 MB while thrashing) |
| > 400, default server limits | 480 | 226 | **6497** sent (≈ 216/s), mostly refused | 94 → 395 MB |

### What held and what did not

- **Memory: confirmed, and below 400 as well.** A thumbnail is decoded to
  at most 960 px a side (`fetch.rs:51-57`, `decode`), which is 3,686,400
  bytes of RGBA. Measured: ≈ 4.1 MB per picture held (1058 MB for 256).
  The reviewer's bound of 400 × 3.7 MB ≈ 1.47 GB is right as a ceiling.
  It was not reached here only because the first round is cut at 256 (see
  below). Thrashing is not needed for this: 320 pictures, fewer than the
  cache's 400, already hold over a gigabyte. Honest thumbnails from the
  native and web uploaders are at most 480 px (≈ 0.9 MB), so honest
  channels hold about a quarter of this.
- **Thrash: confirmed, but only while the rows are rebuilt.** A picture
  that arrives does not rebuild the rows (`ui.rs:1141-1151` only fills the
  slot). In a quiet channel the program asks once and then stops: 256
  GETs, flat for 20 s. Rebuilds come with every message, edit, deletion
  and so on, and every second while an ephemeral message is in view
  (`ui.rs:1897-1918`, not measured). With more than 400 thumbnails, each
  rebuild then evicts every one of them before it is asked for again. The
  refetches went on for the whole 30 s at about 64 a second. Each one is
  an HTTP request, a SHA-256 and a PNG decode, and its result is dropped
  because its slot is gone. RSS stays low during this (≈ 275 MB) because
  nothing survives long enough to be kept.
- **The server's per-address limit does not help, it makes it worse.**
  `core::http` opens one connection per request (`Connection: close`). The
  server refuses beyond 120 a minute. A refused fetch fails fast, its slot
  becomes `Missing`, is evicted, and is asked for again. The client sent
  ≈ 216 requests a second.
- **Corrections to the finding.**
  - `FILES_PER_MSG` is 10, not 20 (`server/src/proto.rs:261`), so the
    attack takes 42 messages of 10. It costs one member 840 uploads. The
    `uploads` budget is 60 at once and then 2 a second, so ≈ 6.5 min alone
    (seconds with several members) and ≈ 2 MB of the daily upload volume.
  - The first round is capped at 256 by the fetcher's queue (`QUEUED`).
    The rest are marked `Missing` at once and stay blank until evicted.
    That is R15-9, seen here: in the 320 case, 64 thumbnails never appear.
- **Not measured:** the member list (`members.rs:91`, faces). Avatars are
  ≤ 160 px (≈ 100 KB), so memory is about 40 MB for 400. The thrash path
  is the same code (`face` → `picture`), but I did not measure how often
  the list is redrawn during a call.

**Severity stays high.** One member, with an hour of ordinary uploads,
makes every native client that opens the channel hold over 1 GB. While the
channel is in use, the client downloads and decodes thumbnails without end
(on every message). This breaks the "pictures" bound that
`docs/ARCHITECTURE.md` names ("made no larger than it is drawn"). An
honest busy image channel reaches the thrash on its own.

### Minimal fix (numbers)

1. **Decode to the drawn size.** A thumbnail is drawn in a box of at most
   400 × 300 (`rich.rs:436-441`), so at twice the density it needs at most
   **800 × 600** (1.9 MB). Better still is `min(side, 480)`, the size
   uploaders make (0.9 MB). Avatars stay at 160.
2. **A byte budget next to the count:** `Pictures` keeps the sum of
   `width × height × 4`, with **192 MB** for everything kept and 400
   entries at most. That is about 100 thumbnails at the largest size, or
   all 400 at honest sizes. Originals stay out of the shared cache. The
   picture viewer holds one (≤ 64 MB) and lets go of it when it closes.
3. **No eviction within one rebuild:** stamp each `picture()` call with a
   rebuild generation. An entry asked for in the current generation is
   never evicted by another one from the same generation. Once the budget
   is full, a further picture of that rebuild is not asked for and shows
   its placeholder. Asking only for rows near the visible range of the
   virtual list also does this.
4. A full fetch queue means "later", not `Missing` (R15-9).

**Guarding tests:** `r15_1_more_pictures_than_the_cache_holds` and
`…_server_limits`. Both need **0–8 refetches while messages arrive** and
**< 400 MB above the RSS at start**. The control
`r15_1_control_fewer_pictures_than_the_cache_holds` passes today. A unit
test of `Pictures` alone with a byte counter would be quicker, but
`Pictures` lives in the binary's window code.

---

## R12-6: downloads skip the fetcher's limits. CONFIRMED (medium)

### How it was reproduced

`native/src/net.rs`, `mod verify_08`, test
`r12_6_downloads_are_held_whole_and_run_without_a_limit` (run it on its
own; it takes ≈ 7 GB):

- A real server with `--max-upload-mb=2147`, so `limits.upload` is
  2,147,000,000 in `ready`.
- The real network thread (`net::start`) connects through a proxy that
  passes everything to the server, except `GET /f/…`. Those it answers
  with `Content-Length: 2147483648` and zeros at full speed: a body that
  no hash matches.
- Three `Cmd::Download` are sent at once, as three clicks on "Save" would
  send them (`rich.rs:551`). RSS of the process is read every 50 ms.

### Results

```
RESULT cap=2047 MB downloads=3 rss_before=48 MB rss_peak=6084 MB held=6036 MB in 135.8s
saved: Some("the file is not the one that was sent")   × 3
```

All three ran at once, each read whole into memory (`http::get` grows one
`Vec`) before the hash was checked. The cap is the server's own number,
clamped to 2 GiB (`download_cap`, `net.rs:3498`). The hash comparison
failed only after 2 GiB had been read, three times.

**Trying to refute it:** each download needs a person to click Save and
pick a file, so a server cannot start them on its own. That limits the
rate, not the size. One click is 2 GiB. An honest server with large
uploads allowed and an honest 2 GB file gives the same memory without any
attack. **Severity stays medium.** This needs a hostile server (or big
honest files) plus clicks. The outcome is the process being killed for
memory, which is more than "ends a call or a connection".

### Minimal fix (numbers)

- A semaphore of **2** downloads at once (separate from the 4 + 256 of
  pictures). A third waits, or is refused with a notice.
- Stream the body to `<target>.part` in pieces of **64 KiB**, hashing as
  it goes. Rename it when the hash matches, and delete it when it does
  not.
- Cap the body at the **signed size** of the file (`meta.files[].s`, to be
  carried in `Cmd::Download`), and at most `MAX_DOWNLOAD`, not at the
  server's `limits.upload`. A longer body is an error at byte `s + 1`.

**Guarding test:** the test above needs **< 256 MB held** for three
downloads. After the fix, the stream is cut at the signed size, so the
proxy's 2 GiB is never read.

---

## R13-5: mixer gains are never forgotten. CONFIRMED (medium)

### How it was reproduced

At crate level, in `native/crates/audio/src/mixer.rs` (tests module):

- `r13_5_control_a_gain_of_nothing_is_silence` passes: `set_gain(id, 0)`
  silences a source.
- `r13_5_a_removed_source_takes_its_gain_with_it` fails today. Source 7 is
  muted and removed, then used again (no `set_gain`, as `net.rs:2978-2990`
  does for someone without a volume): it plays at **0** RMS instead of
  0.21.
- `r13_5_a_muted_person_stays_muted_after_256_tracks` fails today. After
  256 tracks were muted and removed (`sources()` back to 0), a 257th
  `set_gain(id, 0.0)` is dropped and the muted voice plays at **0.21**
  RMS (full).

**Checked in the program:** `remove`/`clear` (`mixer.rs:157-166`) leave
`gains` untouched. `net.rs:3007-3009` (`TrackEnded`) calls only
`mixer.remove`, and the call's end (`net.rs:2932`) calls only
`mixer.clear`. A gain is set for a new track only when the person has a
volume (`net.rs:2978-2990`). One `Mixer` lives as long as the network
thread. The track key is a hash of the str0m `Mid`, and str0m picks mids
at random (`Mid::new()`, `str0m-0.25.0/src/lib.rs:1561`). So reuse
(scenario B) is rare with an honest server and deliberate with a hostile
one, as the finding says. Scenario A is reached honestly after 256 voice
tracks of people with a volume set. For example, 4 such people need 64
joins or reconnects, over the life of the process. I did not drive this
through a hostile voice server end to end. The crate tests and the reading
of `net.rs` above are the evidence.

**Severity stays medium.** A volume the person set (muted) is silently
not applied, which is "do not pass on what would mislead".

### Minimal fix

`Mixer::remove(id)` also removes `gains[id]`, and `clear()` clears
`gains`. `net.rs` sets a gain for every new voice or screen-sound track,
1.0 when the person has no volume, so a stale entry can never apply. With
gains removed together with their source, the map cannot grow past the
live sources (64). A full map then evicts an entry of a source that no
longer exists instead of refusing.

**Guarding tests:** the two `r13_5_*` tests above.

---

## What I could not run

- `./e2e.sh` and `./interop.sh` (the full native suites) were not run.
  Only the new harness ran in the same setup (Xvfb, openbox, lavapipe).
- R15-1's member-list path, and the rebuild once a second with an
  ephemeral message in view, were not measured (see above).
- R13-5 end to end with a hostile voice server: not run (crate level
  only).
- R12-6 was run once. It needs ≈ 7 GB free, so it is `#[ignore]` and
  should be run on its own:
  `cargo test --bin schatter-native verify_08 -- --ignored --nocapture`.
