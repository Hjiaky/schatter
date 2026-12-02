# fix-09: native media, capture, UI and markup

Branch `claude/fix-09-native-media-ui`. Scope: R13-1, R13-2, R13-5..R13-13,
R15-2..R15-8, R15-10..R15-12, R23-1, R23-3..R23-8 (native side), and the
three native checks that failed on `main`.

Every test named below was run once against the code without its fix and
failed there, except where a finding says otherwise.

## Findings

### R13-1: soundboard file that aborts the client (high)
**Fixed** in `ab038f8`. `native/src/sounds.rs` refuses a track whose
`max_frames_per_packet` or `frames_per_block` is over 2^18 before a symphonia
decoder is made. It also makes the f32 sample buffer once rather than for
each packet. A file now ends after 2^18 packets or 2^26 decoded samples,
whichever comes first.
Tests in `sounds::tests`:
- `a_sound_that_asks_for_64_gib_is_refused_and_nothing_aborts`: verifier
  V1's child-process test, un-ignored, with the u8 × 26-channel form added.
  Without the fix the child aborts with `memory allocation of 68719476720
  bytes failed`.
- `a_file_of_millions_of_empty_packets_ends_soon`: about 5 M one-byte
  packets. This takes 5.6 s without the packet cap and under 0.4 s with it.

The MP4s and V1's generator (`make_mp4.py`, now with `--packets`) are in
`native/tests/sounds/`.

### R13-2: a missing share target becomes the whole screen (medium)
**Fixed** in `16b479a`.
- `Capturer::aim` returns `Result` on X11 and Windows. A key that
  `targets()` does not list fails the share and is never replaced by
  `Target::Screen`; this also covers the restart after a reconnect.
- In the UI, a chosen *window* is kept for this run only (`share_window`),
  not in `settings.json`, because window ids name other windows after a
  restart.
- Share and Ctrl+S no longer reuse a target that is gone (a monitor that was
  unplugged, a window that closed, or a window saved by an older version).
  They start nothing and show "What was chosen to share is not there any
  more. Choose again: right click on …" (`native.share.gone`, en and de).

Tests:
- `video::capture::tests::what_is_not_there_is_not_the_whole_screen`.
- `ui::tests::a_share_target_that_is_gone_is_not_shared_nor_anything_in_its_place`.
- `crates/video/tests/share_target.rs`, verifier V5's two tests,
  un-ignored. They need an X display and print "not run" without one. Under
  `xvfb-run` both pass; on the old code they captured 1280×720.

### R13-5: per-track gains never forgotten (medium)
**Fixed** in `bd67b8d`.
- `Mixer::remove` and `clear` forget the gain along with the source.
- When the map is full (1024 entries, which a call cannot reach once
  removals forget gains), gains of sources that are gone make way. A new
  gain is never dropped.
- `net.rs` sets each new voice or screen-sound track's gain from the
  person's volume, or 1.0 when they have none. A gain is therefore always
  the person's and never one left on a reused track id.

Tests: V8's `r13_5_*` tests un-ignored, plus
`r13_5_a_gain_asked_for_holds_when_the_map_is_full`. Three of the four
fail on the old mixer; the control passes both ways, as intended.

The map still holds at most 512 people's volumes (`net.rs`, unchanged). For
a 513th person, a volume applies to their live tracks but is not kept for
their next track. This is a narrow gap that I left as it is.

### R13-6: a window share copies the screen rectangle (low)
**Fixed, by saying so** in `b75dda7`. The share menu shows "A window is
shared as the part of the screen it covers: whatever lies over it is shared
too" (`native.share.windowNote`) whenever a window is offered. Capturing the
window itself (XComposite, `PrintWindow`/WGC) is not done.
No test fails without this change: it only adds words. The i18n test checks
that the key is in every locale.
Proposed Known-gaps wording: *"On X11 and Windows a shared window is read
from the screen where it stands: whatever lies over it (a notification,
another window) is shared too. The share menu says so. Under Wayland the
desktop's portal shares the window itself."*

### R13-7: Wayland share after its stream ends; portal session leaked (low)
**Fixed** in `c340c58`, in `crates/video/src/wayland.rs`.
- A `state_changed` listener fails the share on `Error`, or when the stream
  falls back to `Unconnected` after being connected, and quits the loop.
- A stream thread that returns without being told to stop also fails the
  share, so the last picture is no longer sent for ever.
- A guard sets `stop` on every way out of `Portal::start` that is not a
  share, so a failed `pipewire` spawn ends the portal session.

Tests: `wayland::tests::a_stream_that_ends_ends_the_share` and
`a_start_that_fails_ends_the_portal_session`. These are unit tests of the
decision and of the guard. A real PipeWire session was not run, because
`tests/portal.rs` is manual.

### R13-8: a failed share-sound start leaves the sink and threads (low)
**Fixed** in `5ad9a2d`. Right after `load-module`, the sink is held in a
`ShareSound`, and `parec` goes into it as soon as it is spawned. Any later
`?` therefore drops it, which unloads the sink, stops `share-links` and
kills `parec`.
Test: `share_sound::tests::a_start_that_fails_takes_the_sink_and_its_thread_away`.
It uses a stand-in `pactl` and no `parec`. Without the fix, "the sink is
left".

### R13-9: a sound card thread that does not answer leaks per call (low)
**Fixed** in `983c419`. A process-wide count of card threads that have not
answered yet is kept. While one is stuck, `open_card` starts no other card
thread and reports "the sound card does not answer" immediately.
Test: `devices::tests::a_sound_card_that_does_not_answer_holds_one_thread_not_one_a_call`.
A test hook holds the card thread. Without the fix, ten opens each wait 3 s.

### R13-10: SPS profile list differs from OpenH264's (info)
**Fixed** in `62d7b1d` and `844e06f`. Profiles 118, 128, 134, 135, 138 and
139 (MVC, SVC and 3D) are refused, so `nal.rs` and OpenH264 read the same
size. Test: `nal::tests::sps_of_profiles_openh264_reads_otherwise_are_refused`,
which uses an SPS laid out like High profile.

### R13-11: real-time callbacks allocate and lock (info)
**Not changed.** Nothing a server sends sets the amount. The capture `Vec`
every 20 ms and the output mutexes are bounded. Recycling buffers through a
return channel would be a refactor of `devices.rs` beyond this review. Only
the doc comment needs correcting (see below).

### R13-12: thread list incomplete (info)
**Docs only.** See "Doc changes needed".

### R13-13: `HWND` kept as `u32` (info)
**Fixed** in `16b479a`. `Target::Window { id: isize }` on Windows: the
handle is kept whole and turned back with `as HWND`. This was not compiled
for Windows here. `capture_windows.rs` is written against `windows-sys`
0.59, where `HWND` is a pointer, so `as isize` and `as HWND` are the plain
casts. The release build will compile it.

### R15-2: mentions go to a namesake (medium)
**Fixed** in `31c9745`.
- The id picked in the picker is kept per server, with the name put in the
  line (`Server::mention_picks`, at most 64).
- When a message is edited, its mentions are recovered with their ids.
- When sending, only picked names become `<@id>`, as on the web. A typed
  `@Name` that was not picked stays text.
- Namesakes in the picker show the start of their key.

Test: `ui::chat::tests::a_mention_goes_to_whom_was_picked_not_to_a_namesake`.
This is a unit test of the new `mentioned()`. On the old code there is no
such function: there, the first member by id with that name took the ping.

### R15-3, R23-1, R23-4: quadratic markup, and a re-parse on every rebuild (medium)
**Fixed** in `3c09bd2` and `63ed941`.
- `inline()` remembers, per mark, that a search found no closer, and does
  not search again. A later opener's candidates are a subset of an earlier
  one's, so the result is the same.
- Fence closers are found once and taken with a binary search.
- `make_rows` and `eph_row` take parsed blocks from `chat::Parsed`, keyed by
  message id and the exact text parsed. A rebuild parses only what is new
  or changed. Whatever a rebuild did not ask for is forgotten, so the cache
  holds no more than the rows. Quotes use the same cache.

Tests:
- `markup::tests::marks_and_fences_that_never_close_cost_what_their_length_does`:
  six shapes at `MAX_TEXT`, each under 60 ms in a debug build. Without the
  mark fix, `*a ` took 430 ms; without the fence fix, ```` ```x ```` took
  162 ms. The old 5 s allowance in `anything_a_server_sends_is_read`
  remains as a smoke check.
- `ui::chat::tests::a_rebuild_parses_only_what_is_new_or_changed`: a unit
  test of `Parsed`.

The `make_rows` wiring itself is covered only by `look.rs` and `e2e.rs`,
because building a `Client` in a unit test needs the tray and an
`AppHandle`.

### R15-4: icon-only buttons have no accessible name (medium)
**Fixed** in `1265ed2`. `parts::Named::named(words)` sets `.label` and
`.help` together, and every `icon_btn` uses it (41 calls). The five that had
no words get the web client's: `common.cancel`, `chat.file.remove`,
`common.delete`.
Test: `ui::parts::tests::every_icon_button_has_a_name`. It is a source
check: each `icon_btn` call chain in the window's files must carry `.named(`
or `.label(`. It fails on the old files. A check over Rune's accessibility
tree would be stronger but needs a running window.

### R15-5: quote lookup O(n²) per rebuild (low)
**Fixed** in `63ed941`. A `HashMap` of the log by id is built once per
`make_rows`. No test fails without it: this is a cost, and `make_rows`
cannot be built in a unit test (see R15-3).

### R15-6: member list takes the first 20 000 by id (low)
**Fixed** in `a418d60`. Each section picks its first 500 from all members
with `select_nth_unstable_by`, then sorts those. Names are compared letter
by letter through `char::to_lowercase`, with no new string per comparison.
Test: `ui::members::tests::someone_online_is_listed_whatever_their_key`.
It has 20 001 members, and the last by key is the one online.

### R15-7: ephemeral messages always shown in full (low)
**Fixed** in `63ed941`. They are cut with the same `LONG_CHARS` and
`LONG_LINES` limits and the same "show more" as a message (`shortened`,
`more_toggle`).
Test: `ui::chat::tests::a_long_message_is_cut_until_it_is_opened_ephemeral_or_not`.

### R15-8: links drawn that Rune then refuses (low)
**Fixed** in `3c09bd2`. A link opens `markup::target(url)`: the shown
address with `\ ^ { | }`, brackets after the host, and a lone or `%00` `%`
written as `%xx`, as a browser does.
Test: `markup::tests::every_link_drawn_can_be_opened`. It checks each link
against Rune's `check_link` character rules, copied into the test because
they are not public.

### R15-10: server names drawn uncut (low, hostile server)
**Fixed** in `a324263`.
- `ui::shown_name` (`cut(name_of, 64)`) is used for notification authors,
  both ordinary and ephemeral.
- An error that names someone is cut.
- The audit log's role is cut to 16.

The other places R15-10 listed (bans, invites, audit actor, sound names)
were already cut on this `main`.
Test: `ui::tests::a_name_of_any_length_is_shown_cut`, with a name of
100 000 characters.

`core`'s `name_of` still returns the whole name. Cutting it there belongs
to a core session.

### R15-11, R23-3, R23-5..R23-8: links that mislead; rules that differ from the web (info/low)
**Fixed (native side)** in `3c09bd2`. Aligned with fix-11's "Rules shared
with native" (`claude/fix-11-web-render-desktop`) in a later commit, so
both clients read a message the same way:
1. Whitespace is Unicode's White_Space (`char::is_whitespace`): U+0085 is
   whitespace, U+FEFF is not.
2. A word starts after anything that is not a letter or digit of any
   script, or `_` (unchanged).
3. An address is `http(s)://` up to whitespace, one of `` <>"'` ``, or a
   direction control (U+061C, U+200E, U+200F, U+202A–202E, U+2066–2069).
   Trailing `.,;:!?)]}*|` is dropped, and something other than punctuation
   must follow the scheme. So `…/report‮fdp.exe` links only up to the
   override.
4. An address is skipped whole (its marks do not count) exactly where it is
   one: at a word start, and by rule 3. In `linked` an address that is no
   link is skipped whole too. `http://*****` is not an address, so its
   marks count; `nhttp://x*|*` has an italic `|`.
5. At most 100 formatted pieces (`MAX_PIECES`) per message, counted across
   blocks in order, a mark before what it holds. Code blocks do not count.
   After that the rest is text.
6. The parse is linear (R15-3 above).
7. A link is drawn between LRI and PDI (isolated, left to right), and these
   are not copied. A host with characters beyond ASCII is shown in Punycode
   (RFC 3492, written in `markup.rs`, with no new dependency).

Natively, an address must also have a host a URL parser takes (`host_ok`):
`http://[` and `http://x:port` are text, close to the web's `new URL`. A
link opens `markup::target(url)`, which also writes controls as `%xx`.

Tests: `markup::tests::a_link_cannot_be_turned_around_nor_pass_for_another_host`,
`links_are_found_as_the_web_client_finds_them` and
`a_message_makes_at_most_a_hundred_pieces`.

**Decision taken (conservative):** userinfo (`https://bank.example@evil.example/`)
is still made a link, as on the web. Underlining only the host is not done.

### R15-12: Known gap 20 is out of date (info)
**Docs only.** See below.

## The three native checks that failed on `main`

1. **`every_key_the_window_asks_for_is_there`.** `members.rs` asked for
   `people.details`. The web client renamed that toggle to
   `people.connection` ("Connection details" / "Verbindungsdetails") in
   `eb43866`. Native now uses the same key, so no new words were needed.
   Fixed in `bae25cd`.
2. **`./e2e.sh` → look.rs "a game from the button".**
   - Cause: since `97c8e90` (Schrottdrift, a second game), the picked game
     shows a line about itself ("Eight-ball for two."), and "Invite this
     channel" comes before "Play at this window".
   - The test's fixed click at y=211 landed on that line, so nothing
     started. The program was right; the click was stale.
   - The click now goes to y=281, "Play at this window". Fixed in `7bab1af`.
3. **`./interop.sh` → `member-<id>`.** The test id is still on the entry.
   Since `7b21209`, members below "regular" (anyone joining by invite) are
   *guests*, folded at the bottom of the member list, so the entry was
   never rendered. Changes in `7bab1af`:
   - `interop.mjs` opens the fold (`members-guests`) first.
   - **`e2e/smoke.mjs` failed on main at the same place (line 730,
     `member-${gusId}`)**, so it and `e2e/older.mjs` open the fold the same
     way (an `openGuests` helper). These two files are outside this
     session's listed files; the change is test-only.

   After that, interop stopped at "both join the voice channel": since
   `8cea73b` a single click on a voice channel opens its chat in the web
   client, and two clicks join. `interop.mjs` now double-clicks (`a324263`).

## Protocol changes

None. Nothing on the wire changed. The client now shows some links
differently (Punycode hosts, addresses ending at bidi controls), but what
is sent is unchanged.

## Check results

All checks were run on this branch, on Linux with Xvfb, openbox and
lavapipe.

| Check | Result |
|---|---|
| `native`: `cargo fmt --all` | clean |
| `native`: `cargo clippy --workspace --all-targets` | no warnings |
| `native`: `cargo test --workspace` | all pass. `share_target` says "not run" without a display; under `xvfb-run` its 2 tests pass |
| `native/e2e.sh` | passes (e2e.rs, then look.rs, which includes "a game from the button") |
| `native/interop.sh` | 24 passed, 0 failed, 0 skipped |
| `node e2e/smoke.mjs` | passes (107 steps; it failed on `main` at `member-${gusId}`) |
| `node e2e/older.mjs` | passes (13 steps) |
| root `cargo`, `pnpm --dir client check/test` | not run: nothing under `server/`, `core/`, `proto/` or `client/` changed. The client and server were built for the e2e runs |
| `capture_windows.rs` for Windows | not compiled: no Windows target or MinGW here |

## Doc changes needed

- **`docs/ARCHITECTURE.md` → "Sounds of the soundboard":** replace "decoded …
  inside a guard that turns a decoder's panic into 'not a sound'" with:
  *"decoded inside a guard that turns a decoder's panic into 'not a sound'.
  A panic is all it catches: an allocation that fails aborts. So what a
  file says that a decoder allocates by is checked first (at most 2^18
  frames a packet), and a file is read for at most 2^18 packets and 2^26
  samples."*
- **"Screen sharing" / "The screen is the person's":** add: *"A target that
  was chosen and is not there any more (a window closed or from an earlier
  run, a monitor unplugged) fails the share. The whole screen is never
  shown in its place, and Share or Ctrl+S ask again. A window is kept as
  the choice for the running program only. On X11 and Windows a window is
  read from the screen where it stands, so what lies over it is shared
  too; the share menu says so."* Add the R13-6 sentence to Known gaps if
  that wording is preferred there.
- **"Screen sharing", Wayland:** *"A stream that the desktop ends (its own
  'stop sharing', a closed window) ends the share; the last picture is not
  sent on."*
- **"The native client" → "Threads":** after "the sound card's", add:
  *"the audio crate's `schatter-audio-drain`, `schatter-audio-capture`,
  `schatter-audio-card` (one at a time: while one does not answer, no
  other is started) and `schatter-audio-names`, plus cpal's own callback
  threads; one each per `Devices`."* (R13-12)
- **`native/crates/audio/src/mixer.rs` doc of `mix`, "allocates nothing":**
  this is code, not docs, and I did not change it. A docs or audio session
  may want: *"allocates nothing once the echo reference has reached its
  capacity"* (R13-11).
- **"The native client", voice:** *"How loud a person is played is theirs:
  each of their tracks takes their volume (1 without one), and a track's
  gain goes when the track does."* (R13-5)
- **"The native client", messages:**
  - *"A message is parsed once for its id and text, not on every rebuild;
    parsing is linear in the text."*
  - *"A link is drawn isolated, left to right. It ends at a direction
    control or a character of no width, and its host is shown in Punycode
    when it is not ASCII. It opens with what a browser would write as
    `%xx` written so."*
  - *"A mention goes to whom was picked; a name typed and not picked stays
    text."*
- **Known gap 20 (R15-12):** replace "The native client receives pokes …
  but does not show them or send any yet" with: *"The native client shows
  and sends pokes (4 shown for a server); like the web client, a poke is
  not tied to a time."* Or drop the gap if nothing else is left in it.
- **`docs/testing.md` / `native/README.md`:**
  - `e2e.sh` and `interop.sh` pass again.
  - The share-target tests need `xvfb-run -a -s "-screen 0 1280x720x24"
    cargo test -p schatter-video --test share_target` to do anything; with
    no display they say "not run".
