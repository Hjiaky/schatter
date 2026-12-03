# fix-08: native networking, storage, fetching, pictures

Branch `claude/fix-08-native-net`. Findings of `docs/review/12-native-net.md`,
`13-native-media.md` (R13-3, R13-4), `15-native-ui.md` (R15-1, R15-9),
`verify-04-native-store.md` and `verify-08-native-memory.md`.

Every fix has a test that fails without it: each fix was undone once on its
own and its test run (see "How the tests were checked" at the end). The new
tests are in blocks of their own marked `fix-08` / `fix08`:
`native/src/net.rs` `mod fix_08` (and `mod verify_08`, V8's test brought
over), `native/src/store.rs`, `native/src/fetch.rs` and `native/src/ui.rs`
(`tests`, the `fix08_*` tests), and V4's `native/tests/verify_store/mod.rs`
(included from `src/main.rs` under `cfg(test)`, as V4 did), now un-ignored.
`cargo test` in `native/` runs all of them.

Commits: `dbf8ea5` (storage: R12-1, R12-4, R12-13) and `714334d`
(networking, fetching, pictures: the rest), and this file.

## Per finding

### R12-1 (V4: a long server name locks every server out) — fixed

- `store.rs`: what is written to `server.json` goes through
  `Servers::kept`: a server's name is cut to 64 characters with no control
  characters (`saved_name`, `MAX_SAVED_NAME`, as the window shows it), an
  address or key longer than 512 bytes is no entry of ours, and the lists
  are cut to 64 known and 32 in the rail. `save_servers` refuses to write a
  file larger than `MAX_FILE` (256 KiB): the store never writes what it
  cannot read back. `net.rs` `up` also cuts the name before it saves it.
- A file written before this, larger than `MAX_FILE`, is read once up to
  32 MiB (`MAX_MEND`), cut, and written back: the person's pins are kept,
  not refused for ever.
- A store that cannot be read is said: `Store::servers_readable`, and the
  `net` thread tells the window at start (`Update::Notice` with the path
  and "not readable; remove it to start over"), instead of an empty rail
  with no word.
- Tests: `store::tests::fix08_a_long_server_name_is_cut_and_the_file_stays_readable`,
  `fix08_a_file_too_large_from_before_is_mended`,
  `fix08_a_file_that_cannot_be_read_is_said`; V4's
  `verify_store::r12_1_a_long_server_name_does_not_lock_out_every_server`
  (real server with a 300 KiB name, a second start of the program) and
  `verify_store::r12_1_store_saves_what_it_cannot_read_back` (whose last
  assert read the store after its directory was removed; it now reads it
  before).
- **Left to fix-06/07:** the core cutting `ServerInfo` strings (`name`,
  `version`, `build`, `icon`) in `ready` and `server`, with its
  `core/tests/hostile.rs` case and `damaged.rs` line. The native fix does
  not depend on it.

### R12-2 (V4: repeated `file_ticket` multiplies uploads and memory) — fixed

- `net.rs` `ticket(server, id, url)`: a ticket is taken only for the part
  under way (`transfer`: part 1 the thumbnail's transfer id, part 2 the
  file's), only from the upload's own server, and only while one was asked
  for (`asked_at.take()`): a repeat starts nothing.
- `fetch::Prepared::data` is `Arc<[u8]>`: the upload task shares the bytes,
  it does not copy them.
- Tests: `net::fix_08::r12_2_a_ticket_is_taken_once_and_only_from_its_server`;
  V4's `verify_store::r12_2_repeated_tickets_start_one_upload` (16 ticket
  frames for one 100 MiB file through a proxy: one `PUT`, < 400 MiB) and
  `r12_2_baseline_one_ticket`.

### R12-3 (a server can restart screen capture again and again) — fixed

- `net.rs`: `screen_ready` starts a share only when the person asked and
  none runs (one share at a time; slots offered while one runs are not
  handed back either). `screen_ended` clears `want_share`: a share the
  server ended is started again only by the person.
- Test: `net::fix_08::r12_3_a_server_cannot_start_the_share_again_and_again`
  (ten offers alternating with and without slots: one start). It drives the
  two decisions the handlers make, not a hostile voice peer: there is no
  fake SFU in `native/` to drive offers with.
- **Left open:** `Portal::start` (`native/crates/video/src/wayland.rs`)
  still cannot be cancelled through the `stop` flag while the portal's
  dialog is open; with the fix above it is opened once per request of the
  person, not once per offer. The crate is fix-09's (capture).

### R12-4 (V4: `server.json` written from two threads, torn for good) — fixed

- `Store` holds a `Mutex` (`servers_lock`) across every read, change and
  write of `server.json` (`pin`, `save_server`, `list`, `add`, `remove`,
  `unpin`, `active`, `set_active`, `servers_readable`).
- `write_bytes` writes each file through a temporary file of its own
  (`<name>.<pid>.<counter>.tmp`), removes it if the write or the rename
  fails, so no two writes share one, for every file of the store.
- A file torn before this (whole JSON followed by the tail of a longer
  one, as V4 found it) is mended: the whole value at its start is read and
  written back, with its pins.
- Tests: V4's `verify_store::r12_4_two_threads_lose_neither_pins_nor_the_file`
  and `r12_4_a_shared_temporary_file_can_tear_server_json`;
  `store::tests::fix08_a_torn_file_is_mended_without_losing_pins`,
  `fix08_writes_at_once_leave_whole_files`.

### R12-5 (one server that stops reading holds every server and the call) — fixed, with a remainder

- `net.rs` `send_to(server, …)`: a send to one server runs on a task of
  its own, counted per connection (`Conn::outbox`, at most `OUTBOX` = 64
  waiting); past that it fails at once (a message is `NotSent`, an
  ephemeral transfer `EphFailed`). The `net` task no longer awaits a
  server's queue for: `Cmd::Request`, `Say`, `Edit`, `React`, `Delete`,
  `Act`, `EphCancel`, `CancelUpload`, `SetName`, `SetAvatar`, `Poke`, the
  avatar sent on `up`, and the pieces of an ephemeral transfer
  (`eph_next`, now not `async`): a server that acks faster than it reads
  fills only its own outbox, and the transfer then fails.
- Test: `net::fix_08::r12_5_a_server_that_stops_reading_holds_up_no_other`
  (two real servers; B behind a proxy that stops reading; 800 messages of
  32 kB to B; A's message still comes, and some to B are refused). Without
  the fix A's message does not come within the test's 10 s (the `net`
  task waits up to ~70 s).
- **Left open** (proposed Known-gaps wording): "The native client still
  awaits a server's request queue on its one network thread for the call
  (`Call` join, state, screen, watch), for tables (join, leave, send,
  invite) and for sending an ephemeral message itself; a server that stops
  reading while one of these is sent can hold the other servers for as
  long as its connection may stay silent (about 70 s)." These carry
  results the code after them needs; moving them needs a reply channel
  per call site.
- `pass` still awaits room in the window's queue on purpose: that is where
  a flood is made to wait (shared by all servers, as the doc says).

### R12-6 (V8: downloads skip the fetcher's limits) — fixed, streaming left open

- `Cmd::Download` carries `size`, the size the message (or the files
  list) names, and no more is read: `download_cap(size)` = the size, at
  most `MAX_DOWNLOAD` (2 GiB), no longer the server's `limits.upload`.
  A longer body is refused by the core's HTTP reader before it is read.
- At most `DOWNLOADS_AT_ONCE` = 2 run; up to `DOWNLOADS_QUEUED` = 16 wait,
  more are refused with "too many downloads at once".
- The file is written beside its place (`<name>.part`) and renamed there
  once its hash is the signed one; a failed write leaves nothing.
- The two callers in the window (`ui/rich.rs` file in a message,
  `ui/dialogs.rs` files list) pass the size: one line each.
- Tests: `net::fix_08::r12_6_downloads_run_two_at_a_time_and_stop_at_their_size`;
  V8's `verify_08::r12_6_downloads_are_held_whole_and_run_without_a_limit`,
  un-ignored (its junk body is now 768 MiB, not 2 GiB, so that it stays
  within a small machine while it fails; with the fix it reads nothing).
- **Left open:** streaming to the file while hashing. The core's HTTP
  client returns whole bodies only; streaming needs a `core::http` call
  that hands the body over in pieces, and `core/src/http.rs` is being
  changed by another session (R10-11). The bound now is two downloads
  held whole at once, each at most its signed size and 2 GiB. Proposed
  Known-gaps wording: "A download is held in memory until its hash is
  checked: at most two at once, each no larger than the size its message
  signed (and 2 GiB); it is not yet streamed to the file."

### R12-7 (the retry wait goes back to 1 s at every handshake) — fixed

- `net.rs`: `up` notes when the connection came up (`Conn::up_at`); the
  wait is reset to 1 s in `lost` only after a connection that lasted
  `STAYED_UP` (30 s). A person's own Connect or Retry still starts at 1 s.
- `Store::save_server` writes nothing when nothing changed, so a reconnect
  does not rewrite and fsync `server.json`.
- Tests: `net::fix_08::r12_7_a_server_that_closes_at_once_is_tried_ever_more_slowly`
  (a proxy that closes each WebSocket 300 ms after it came up: at most 6
  connections in 12 s, was about 12);
  `store::tests::fix08_a_server_saved_again_unchanged_is_not_written`.

### R12-8 (one fetcher for all servers) — fixed

- `fetch.rs`: each server has a share of the fetcher: at most
  `SERVER_AT_ONCE` = 2 running and `SERVER_QUEUED` = 64 waiting, within
  the 4 and 256 of all. A server's request waits for its own turn before
  it takes one of the four.
- A request refused because its server's share is full is now
  `Update::PictureLater` (asked for again when drawn next), not missing
  (R15-9).
- Test: `fetch::tests::fix08_a_slow_server_does_not_hold_up_the_pictures_of_another`.

### R12-9 (`send_pieces` alternating 409/204 never ends) — fixed

- `fetch.rs` `send_pieces`: at most every piece twice and 8 more sends,
  whatever the server answers.
- Test: `fetch::tests::fix08_an_upload_sent_back_again_and_again_ends`.

### R12-10 (decoding bound is per decode) — fixed in the module doc

- The doc of `fetch.rs` now says 256 MB *each*, and about 1.3 GB at worst
  with four at once; see "Doc changes needed". No code change: the
  per-server shares do not change the global four.
- Test: none; it is a sentence.

### R12-11 (ticket and transfer error matched by id alone) — fixed

- With R12-2: `transfer(server, id)` matches the part under way of an
  upload of that server; a `file_ticket` or an `error` from another server
  does nothing.
- Test: `net::fix_08::r12_2_a_ticket_is_taken_once_and_only_from_its_server`
  (a ticket and the error check from another server).

### R12-12 (inventory: `untold`, the picture channel) — fixed

- `untold` (updates of the `net` thread's own while the window takes
  nothing): past `UNTOLD` = 256 the oldest *notices* (and `EphGot`) go
  first; statuses, upload results, `Saved` and pictures are kept up to
  `UNTOLD_KEPT` = 1024. They are bounded by what is under way (32 servers,
  64 uploads, 256 fetches, 16 downloads).
- The picture channel stays unbounded in type; it carries one answer per
  fetch started, so at most the 256 the fetcher holds.
- Test: `net::fix_08::r12_12_statuses_outlast_notices_while_the_window_takes_nothing`.

### R12-13 (local storage details) — fixed, Windows ACL not a bug here

- The directory is fsynced after each rename (Unix).
- `read` (and `avatar`) now read through `read_up_to`: the file opened is
  the one checked, and no more than the limit is read (the time-of-check
  gap is closed).
- Windows ACL: not changed. `identity.json` relies on the profile's ACL,
  which is the user's own; the doc's "readable by its owner only" should
  say "on Unix" (see "Doc changes needed").
- Test: covered by `fix08_writes_at_once_leave_whole_files` (no temporary
  file left) and the existing store tests; an fsync cannot be observed in
  a test.

### R13-3 (more than four decode threads) — fixed

- `net.rs` `decode_on_a_thread` counts running decoder threads
  (`Worker::decoders`, a guard that counts down when the thread returns),
  ended tracks' threads included, and starts none past `MAX_DECODERS`.
  A thread whose track ended (`live` false) drops what is still queued
  instead of decoding it.
- Test: `net::fix_08::r13_3_decoder_threads_are_counted_until_they_end`.

### R13-4 (Opus decoded on the net thread without a rate limit) — fixed

- `net.rs` `AudioBudget`: per track, packets are decoded only as fast as
  their own length (read from the Opus TOC, RFC 6716 3.1) allows, at 1.5
  times real time with half a second ahead; what comes faster is dropped
  before it reaches the mixer. Someone speaking (20 ms every 20 ms, with
  jitter) loses nothing.
- Test: `net::fix_08::r13_4_opus_is_decoded_no_faster_than_it_plays`.
- Note: 64 tracks at 1.5 × still cost what 96 honest voices would; that is
  the bound the mixer's 64 voices already set.

### R15-1 (V8: picture cache by count, 1.1 GB and a refetch loop) — fixed

- `fetch.rs`: a thumbnail is decoded to at most 800 px a side (it is drawn
  in a box of at most 400 × 300).
- `ui.rs` `Pictures`: a byte budget, `MAX_PICTURE_BYTES` = 192 MB, next to
  the 400 pictures; a picture that is loading counts as the most it can
  come to (`fetch::most_bytes`), so the budget holds when they arrive.
- Nothing drawn within `PICTURE_KEPT` (5 s) is let go of to make room:
  the pictures of one drawing (a rebuild of the rows, the member list)
  never push each other out. When there is no room, a picture is not asked
  for and shows its placeholder; it is asked for at a later drawing. So no
  refetch loop.
- `ui/chat.rs`: the rows ask for their pictures newest first, so that the
  bottom of the channel, on screen when it is opened, has them.
- `ui.rs` `second`: when thumbnails came since the rows were made, the
  rows are made again (once a second at most), so that what had no room
  before is asked for as room comes.
- Tests: `ui::tests::fix08_one_drawing_does_not_push_its_own_pictures_out`,
  `fix08_pictures_are_bounded_by_bytes`,
  `fetch::tests::fix08_a_thumbnail_is_decoded_no_larger_than_it_is_drawn`.
  V8's `native/tests/verify_memory.rs` and `native/verify_memory.sh` are
  brought over; they need a display, so they stay `#[ignore]` with the
  reason "needs a display" (not "open"), as `e2e.rs` does; run
  `./verify_memory.sh`. Result, all three pass: 320 thumbnails, 78
fetched while quiet, 0 while messages came, RSS 102 → 451 MB; 480
thumbnails, with and without the server's limits per address: 78 and 0,
95 → 450 MB (was 1914 and 6497 refetches, 857 and 1151 MB). With
thumbnails of 960 px (decoded to 800 px), 192 MB holds about 75 of them;
the rest show their placeholder until room comes. Honest 480 px
thumbnails need about a third of that.

### R15-9 (a failed picture stays failed; the viewer says Loading for ever) — fixed

- A picture refused because the fetcher's share is full is
  `Update::PictureLater`: its slot is dropped and it is asked for when
  drawn next.
- A picture that did not come (`Pic::Missing`) is asked for again after
  `MISSING_FOR` (60 s).
- The picture viewer (`ui/dialogs.rs`, one arm) says "The picture could
  not be read." (`core.picture.notRead`, an existing key) for a picture
  that did not come, instead of "Loading".
- Test: `ui::tests::fix08_a_failed_picture_is_asked_for_again`.

## Files outside the list this session owns

- `native/src/ui/rich.rs` and `native/src/ui/dialogs.rs` (fix-09's): one
  line each to pass a file's size to `save_file`, and in `dialogs.rs` the
  viewer's "could not be read" arm (R15-9).
- `native/tests/verify_store/mod.rs`, `native/tests/verify_memory.rs`,
  `native/verify_memory.sh`: the verifiers' tests, brought over.

## Protocol

No change other implementations can see. `Cmd` and `Update` are the native
client's own (`Cmd::Download` has `size`, `Update::PictureLater` is new).

## Doc changes needed

1. `docs/ARCHITECTURE.md` → "The native client" → **One thread owns the
   connections**: replace "A lost one is tried again after 1, 2, 4 … 30
   seconds with a little chance in it, to the same server key or not at
   all." with: "A lost one is tried again after 1, 2, 4 … 30 seconds with
   a little chance in it, to the same server key or not at all; the wait
   starts over from a second only after a connection that lasted 30
   seconds, so a server that lets one in and closes at once is tried ever
   more slowly. What is sent to one server goes on a task of its own, at
   most 64 waiting for it: one that stops reading holds up only what goes
   to it."
2. Same section, **Pictures and files**: replace from "At most four
   requests run and 256 wait" to "the window keeps 400 at most." with:
   "At most four requests run and 256 wait, of which one server has at
   most two running and 64 waiting; what finds its queue full is asked for
   again when it is drawn next. A file named in a message is checked
   against the SHA-256 its author signed before it is shown or saved. A
   picture is decoded off the window's thread, no larger than 8192 pixels
   a side and 256 MB each while decoding (with four at once, about 1.3 GB
   at worst), and made no larger than it is drawn (a thumbnail 800 pixels
   a side); the window keeps 400 at most and 192 MB of them, never lets go
   of one drawn in the last 5 seconds to make room (what does not fit then
   waits as a placeholder), and asks again for one that did not come after
   a minute. A download is read up to the size its message names (2 GB at
   most), two at a time and 16 waiting, checked against its hash, and
   written beside its place and renamed into it."
   Keep the sentence on uploads, and add after "resume where the server
   says they stopped": ", with at most every piece twice and 8 more sends;
   a ticket is taken once, for the part asked for, from the upload's own
   server".
3. Same section, **Screens**: after "Up to four screens are watched at
   once; each has a decoder thread of its own" add: "(counted until the
   thread has ended, also after its track did; what was still queued for
   an ended track is dropped)". And after "Each voice that arrives is
   decoded into a queue of its own" (the **Sound** item) add: ", no faster
   than 1.5 times its own length, half a second ahead at most; what comes
   faster is dropped before it is decoded".
4. Same section, **The screen is the person's**: add: "A share the server
   ends is started again only by the person, and one runs at a time."
5. Same section, **What is kept**: replace "`server.json`: the servers in
   the rail and the key of every server that was reached (64 at most),
   under one spelling of its address — if that file cannot be read, no
   server is taken on trust;" with: "`server.json`: the servers in the
   rail and the key of every server that was reached (64 at most, each
   name cut to 64 characters), under one spelling of its address, changed
   under a lock and written through a temporary file of each write's own,
   never larger than it can be read back — if that file cannot be read, no
   server is taken on trust and the person is told why; one torn or
   written too large by an older version is mended with its keys;" and
   "readable by its owner only" with "readable by its owner only (on Unix;
   on Windows the profile's own permissions)".
6. Same section, **Threads**: "a `decode` thread per watched screen (4 at
   most)" → "a `decode` thread per watched screen (4 at most, those of
   ended tracks counted until they end)"; and "tokio's blocking pool, for
   decoding pictures and sounds and opening the sound card" → "tokio's
   blocking pool, for decoding pictures and sounds, opening and closing
   the sound card, and reading and writing the files the person picks or
   saves".
7. Same section, **Queues**: after "64 from the network tasks;" add: "64
   sends waiting for each server; 256 updates of the network thread's own
   while the window takes nothing (notices go first past that; statuses,
   upload results and pictures are kept, 1024 at most); one answer per
   picture fetched;". And "requests for pictures and files as above" →
   "requests for pictures as above; 2 downloads running and 16 waiting".
8. Same section, **Pictures and media**: "400 pictures in the window" →
   "400 pictures and 192 MB of them in the window".
9. `native/README.md`, where the tests are listed (if it lists them):
   `./verify_memory.sh` runs V8's memory measurement of the picture cache
   in a window on Xvfb (needs `xvfb openbox mesa-vulkan-drivers`).
10. Known gaps: add the two entries proposed under R12-5 and R12-6, and
    one for R12-3's portal: "Under Wayland, a screen share's portal dialog
    cannot be cancelled while it is open; it is opened once per request of
    the person."

## Checks

All in `native/`, on this branch:

- `cargo fmt --all`: clean. `cargo clippy --workspace --all-targets`: no
  warnings.
- `cargo test --workspace`: all pass except
  `ui::i18n::tests::every_key_the_window_asks_for_is_there` (no words for
  `people.details` in `ui/members.rs`), which fails on main too (fix-09's).
- `./e2e.sh`: the notification and tray tests and `e2e` pass; `look`
  fails at "the program never said: a game from the button", as on main
  (fix-09's).
- `./interop.sh`: fails waiting for `member-<id>`, as on main (fix-09's).
- `./verify_memory.sh` (V8): 3 passed (above, under R15-1).
- Nothing outside `native/` and this file was changed, so the root
  workspace's and the web client's checks were not rerun.

## How the tests were checked

Each fix was undone on its own (a script replaced the fixing lines, ran
the named test, and put them back), and every one of these tests then
failed:

| Fix undone | Test that failed |
|---|---|
| R12-2: ticket taken without one asked for | `fix_08::r12_2_…` |
| R12-11: ticket from any server | `fix_08::r12_2_…` |
| R12-3: `screen_ended` keeps `want_share` | `fix_08::r12_3_…` |
| R13-3: no count of decoder threads | `fix_08::r13_3_…` |
| R13-4: no audio budget | `fix_08::r13_4_…` |
| R12-12: oldest updates drained whatever they are | `fix_08::r12_12_…` |
| R12-7: wait reset at every handshake | `fix_08::r12_7_…` |
| R12-6: cap from `limits.upload` | `fix_08::r12_6_…` |
| R12-6: no limit of two at once | `fix_08::r12_6_…` |
| R12-5: `Say` awaited on the net task | `fix_08::r12_5_…` |
| R12-9: no overall end of sends | `fetch::tests::fix08_an_upload_…` |
| R12-8: one share for all servers | `fetch::tests::fix08_a_slow_server_…` |
| R15-1: thumbnails at 960 px | `fetch::tests::fix08_a_thumbnail_…` |
| R15-1: recently drawn pictures evicted | `ui::tests::fix08_one_drawing_…` |
| R15-1: no byte budget | `ui::tests::fix08_pictures_are_bounded_by_bytes` |
| R15-9: a missing picture never asked again | `ui::tests::fix08_a_failed_picture_…` |
| R12-1: names not cut | `store::tests::fix08_a_long_server_name_…` |
| R12-1: oversized file not mended | `store::tests::fix08_a_file_too_large_…` |
| R12-4: torn file not mended | `store::tests::fix08_a_torn_file_…` |
| R12-4: no lock (a new mutex per call) | `verify_store::r12_4_two_threads_…` |
| R12-4: one shared `.tmp` | `store::tests::fix08_writes_at_once_…` |
| R12-7: unchanged server written again | `store::tests::fix08_a_server_saved_again_…` |
