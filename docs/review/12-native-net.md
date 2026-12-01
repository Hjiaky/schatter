# Review 12: native client, networking and storage — gap report

Reviewer area 12. Review only: no code was changed.

## 1. Scope

Files read in full or in the relevant parts: `native/src/net.rs`, `native/src/fetch.rs`,
`native/src/store.rs`, `native/src/offer.rs`, `native/src/desktop.rs`, `native/src/main.rs`.
Where a finding depends on code outside these files, that code was read too: `core/src/session.rs`
(`Handle::request`, `QUEUE`, `write`), `core/src/voice.rs` (`ScreenReady`), `core/src/wire.rs`
(`ServerInfo`), `native/src/ui.rs` (pictures, `set_active`) and `native/crates/video/src/wayland.rs`
(`Portal::start`).

Held against: CLAUDE.md ("The core trusts no server", and the sentence on `native/`),
`docs/ARCHITECTURE.md` → "The Rust core", "The native client" (threads, queues, pictures) and
"Known gaps".

Build: `cd native && cargo check` fails in this container because a `system-deps` build script
cannot find the system libraries listed in `native/README.md`. Every finding below comes from
reading the code. None was confirmed by running it.

The rule this report holds the code to:

> what arrives from a server, as a frame or as media, ends a call or a connection at worst, and
> starts no more threads, queues or pictures than "The native client" names.

## 2. Findings

| ID | Sev. | Where | In short |
|---|---|---|---|
| R12-1 | high | `net.rs:1194-1203`, `store.rs:287,351-361,399-402,630-645` | A server's name, which nothing bounds, is written to `server.json`. A name over 256 KiB makes the file unreadable, and after that every server is refused, on every start |
| R12-2 | high | `net.rs:1392-1395`, `net.rs:2256-2300` | Each repeated `file_ticket` starts another upload task holding its own full copy of the file. A server can use this to make the program run out of memory |
| R12-3 | medium | `net.rs:3062-3083`, `net.rs:3417-3436`, `video/src/wayland.rs:42-75` | While the person shares, a server that alternates offers with and without screen slots starts a new `share` thread and a new capture each time. Under Wayland each one is also a new portal dialog and threads that pile up |
| R12-4 | medium | `store.rs:375-467,669-673`, `ui.rs:917`, `net.rs:1200,1488,1497,1522` | `server.json` is read, changed and written from two threads with no lock, through one shared `server.tmp`. A pin can be lost, or the file left torn |
| R12-5 | medium | `net.rs:1006-1018`, `net.rs:2438-2484`, `net.rs:1581`, `core/src/session.rs:123,293-295,884-893` | The single `net` task awaits one server's request queue. A server that stops reading holds every other server and the call for up to about 70 s, and it can bring this about itself |
| R12-6 | medium | `net.rs:2577-2607`, `net.rs:3498-3500` | Downloads skip the fetcher's limits. Each one holds up to 2 GiB in memory (the cap follows the server's `limits.upload`), and nothing limits how many run at once |
| R12-7 | low | `net.rs:1213`, `net.rs:1458-1475`, `net.rs:1148-1160` | The retry wait goes back to 1 s at every handshake. A server that accepts and then closes is reconnected to about once a second for ever, with an fsync of `server.json` and a full `ready` each time |
| R12-8 | low | `net.rs:955`, `fetch.rs:143-182`, `ui.rs:1141-1151,1946-1966` | One fetcher serves all servers. One server's slow pictures fill its 4 slots and 256 places, and other servers' pictures are then kept as missing |
| R12-9 | low | `fetch.rs:549-615` | `send_pieces` never ends if a server alternates `409 {at:0}` and `204` |
| R12-10 | info | `fetch.rs:156-176,187-196` | The doc says 256 MB while decoding. With 4 decodes at once, the real bound is about 4 × (256 MB + 64 MB body) |
| R12-11 | info | `net.rs:1392-1395,1431-1436,2256` | `file_ticket` and a transfer's `error` are matched by id alone, not by the server they came from |
| R12-12 | info | `net.rs:798,923,987-1001` | The doc's inventory leaves out the `untold` queue (256, oldest dropped, statuses included), the unbounded picture channel, and the other jobs given to the blocking pool |
| R12-13 | info | `store.rs:630-695` | Local storage details: the directory is not fsynced after a rename, Windows gets no ACL, and there is a short time-of-check/time-of-use gap in `read` |

### R12-1 — a server's name can make `server.json` unreadable (high)

- **Where:** `net.rs:1194-1203` (`up`: `Saved { name: ready.server.name.clone(), .. }` then
  `store.save_server`). `store.rs:375-395` writes the name with no length check.
  `store.rs:287` sets `MAX_FILE = 256 KiB`. `store.rs:630-645` makes `read` fail on any file
  larger than that. `store.rs:351-361` turns that failure into an error from `servers()`.
  `store.rs:365-372` (`pin`) and `store.rs:399-402` (`list`, which returns an empty list on
  error) depend on it. Nothing in `core/src/wire.rs:427-451` (`ServerInfo.name: String`) or in
  the session limits the name below the 16 MB frame.
- **Rule broken:** "nothing a server, a network or a file sends may panic, hang or grow without
  end" and "ends a call or a connection at worst". It also breaks the doc's own description
  ("if that file cannot be read, no server is taken on trust"): here one server makes the file
  unreadable on purpose.
- **Scenario:** a server the person visits once (from an invite link) sends `ready` with a
  `server.name` of 300 kB. `save_server` writes it, because the write path has no size check.
  From then on, `servers()` fails with "too large". At the next start `store.list()` is empty,
  so the rail is empty. `Cmd::Connect` to any server goes through `add` → `pin` → `Err`, which
  gives `ConnStatus::Failed`. `save_server` fails as well. The only way out is to delete
  `server.json`, and that throws away every pinned server key. One hostile server ends every
  other connection, on every run.
- **Known gaps?** no.
- **Fix:** bound and clean the name before it is stored (for example, the 64 characters
  `ui.rs:253` already cuts to, with no control characters). Better still, have the core cut
  `ServerInfo.name` (and `version`, `build`, `icon`) to fixed lengths in `ready` and `server`,
  as it already does for cards. Also make `save_servers` refuse to write more than `MAX_FILE`,
  so that the file it writes can always be read back.
- **Test:** a store test that saves a `Saved` with a 1 MB name and checks that `pin` and `list`
  still work. A `core/tests/hostile.rs` case with a `ready` whose `server.name` is 1 MB, plus a
  line for it in `damaged.rs`.

### R12-2 — repeated `file_ticket` frames multiply upload tasks and memory (high)

- **Where:** `net.rs:1392-1395` passes every `Frame::FileTicket` to `ticket(id, url)`, and the
  core does not drop repeats. `ticket` (`net.rs:2256-2300`) finds the `Sending` whose thumbnail
  or file transfer id matches, sets `asked_at = None` and never marks the transfer as started.
  Each call then makes a full copy (`prepared.data.clone()`, `net.rs:2275`) and spawns a new
  `fetch::send_pieces` task. Nothing stops a second ticket for the same id: `part` stays 1 or
  2, and `find` keeps matching.
- **Rule broken:** "starts no more threads, queues or pictures than 'The native client'
  names". The doc says "Uploads go in pieces against a ticket, two at a time and 64 at most".
  It also breaks "nothing a server … sends may … grow without end".
- **Scenario:** the person attaches a 100 MB video. The server answers `file_begin` with 1000
  `file_ticket` frames for the same id, about 100 bytes each. The client makes 1000 copies of
  100 MB (about 100 GB) and 1000 concurrent uploads. The process is killed for lack of memory
  and takes every server and the call with it. With fewer frames, the uploads still compete,
  and the first `201` or failure decides `part_done` for all of them.
- **Known gaps?** no.
- **Fix:** take a ticket only while `asked_at.is_some()` (a ticket is awaited), and clear the
  awaited id once one has been taken. Also check that the ticket came from
  `s.upload.server` (see R12-11). Share the bytes as `Arc<[u8]>` rather than cloning them.
- **Test:** a test against a fake server that answers one `file_begin` with two `file_ticket`
  frames. It should check that exactly one `PUT` sequence happens, and that memory does not
  double.

### R12-3 — a server can restart screen capture again and again while the person shares (medium)

- **Where:** `core/src/voice.rs:275-286` raises `ScreenReady` whenever a server offer brings
  screen slots after one without them, and `ScreenEnded` the other way round. In the native
  client, `ScreenEnded` sets `call.share = None` but leaves `want_share` set (`net.rs:3079-3083`).
  The next `ScreenReady` (`net.rs:3062-3077`) calls `share_on_a_thread` again. That function
  starts `share-sound` (Linux: a new sink through `pactl`) and a new `share` thread. On Wayland
  that thread calls `Portal::start` (`net.rs:3432`), which "waits while the person chooses"
  (`video/src/wayland.rs:42-75`) and starts its own `portal` thread. The `stop` flag of the
  dropped `Share` is read only inside the capture loop (`net.rs:3453`). A thread still waiting
  in the portal dialog therefore does not stop.
- **Rule broken:** "starts no more threads, queues or pictures than 'The native client' names".
  The doc names one `share` thread while sharing, with `portal` and `pipewire` under Wayland.
  It also breaks "The screen is the person's".
- **Scenario:** the person shares on Wayland. The server sends `renegotiate` offers that
  alternate with and without screen slots, once a second. Each cycle opens another portal
  dialog and leaves another `share`, `portal` and `share-sound` thread (with its sink) waiting.
  On X11, each cycle re-opens capture and the encoder, which costs work but leaves no threads
  behind.
- **Known gaps?** no.
- **Fix:** when the server ends the screen, clear `want_share` (or count it as a refusal), so
  that only the person starts sharing again. Or start a new share only if `call.share.is_none()`
  and no portal is still pending. Let `Portal::start` be cancelled through the `stop` flag.
- **Test:** a `core`-level (or `net`) test with a fake voice peer that alternates offers. It
  should check that `share_on_a_thread` is called at most once per request from the person.

### R12-4 — `server.json` is changed from two threads without a lock (medium)

- **Where:** `Store` holds no lock around `servers()` → change → `save_servers()`
  (`store.rs:375-467`). The window's thread calls `set_active` (`ui.rs:917`). The `net` thread
  calls `save_server`, `add`, `unpin` and `remove` (`net.rs:1200,1488,1497,1522`). Both write
  through `write_bytes`, which uses the same temporary path `server.tmp` (`store.rs:669-673`)
  and opens it with `truncate`.
- **Rule broken:** "nothing a server, a network or a file sends may panic, hang …". The doc
  also says "if that file cannot be read, no server is taken on trust", and a torn file makes
  that apply to every server. Pinning has to hold across runs.
- **Scenario:**
  1. Lost pin: the person switches servers (`set_active` reads the old file) while a first
     visit's `up` → `save_server` adds a new `Saved`. `set_active` then writes the old list
     back, and the new server's key is gone. The next run takes any key at that address.
  2. Torn file: both threads open `server.tmp`, and one `rename`s while the other is still
     writing. `server.json` is left half written, and R12-1's result follows: everything is
     refused until the file is deleted.

  R12-7 makes this window open about once a second whenever a server accepts and then drops
  the connection.
- **Known gaps?** no.
- **Fix:** put a `Mutex` in `Store` around every read, change and write of `server.json` (and
  of the other files). Use a temporary file name unique to each write (with the pid and a
  counter) before the rename.
- **Test:** a store test that runs `set_active` and `save_server` from two threads 10 000 times.
  It should check that the file always parses and that no saved key is lost.

### R12-5 — one server can hold up the `net` task, and with it every server and the call (medium)

- **Where:** the worker runs everything on one task (`net.rs:1046-1084`). Several handlers
  `await` per-server sends inside it: `Handle::request` "Waits while the queue is full"
  (`core/src/session.rs:291-295`, `QUEUE = 256` at `:123`), and a write may take as long as the
  server may stay silent, about 70 s (`session.rs:882-893`). Examples are `eph_next` →
  `handle.eph_piece(..).await` (`net.rs:2470`), `Cmd::Request` (`net.rs:1581`) and
  `Cmd::SetName` (one server after another). `pass` also awaits room in the window's queue
  (`net.rs:1006-1018`), and that queue is shared by all servers.
- **Rule broken:** "ends a call or a connection at worst". Here one server's behaviour reaches
  the call on another server and every other connection. The doc says the window "never waits
  for the network", which holds, but the `net` thread does wait.
- **Scenario:** the person sends an ephemeral file of 1 MB to server B. B sets
  `limits.eph_piece` to 1024 (`net.rs:2378`, clamped to at least 1024), stops reading the
  socket, and sends `eph_ack` frames quickly. Each ack queues another piece. After about 256
  pieces, `eph_next` waits in `request`, and for up to about 70 s no frame of any server is
  read, no voice event is handled (`next_voice` is not polled, so the call on server A loses
  its sound), and no reconnect is made. Server B can then repeat this after it reconnects.
- **Known gaps?** no.
- **Fix:** use `try_send` (or a short timeout) for everything sent from the worker loop, and
  fail that one transfer or request when its server's queue is full. Pace `eph_next` on the
  client's own side: one piece out per ack, and drop acks that arrive while a piece is still
  queued.
- **Test:** a test with a fake server that stops reading and floods `eph_ack`. It should check
  that frames from a second fake server are still delivered within a second.

### R12-6 — downloads skip the fetcher's limits and hold up to 2 GiB each (medium)

- **Where:** `Cmd::Download` → `download` (`net.rs:2577-2607`) spawns a task per request, with
  no semaphore and no count, and holds the whole body in memory (`http::get` with
  `Limits::new(max, 600 s)`). `max = download_cap(conn.limits.upload)`, which is the server's
  own number clamped to between 64 MiB and `MAX_DOWNLOAD = 2 GiB` (`net.rs:590,3498-3500`).
  The hash is checked only after everything has been read.
- **Rule broken:** the doc says "Pictures and files (`fetch.rs` …). At most four requests run
  and 256 wait", and "requests for pictures and files as above". It also breaks "nothing a
  server … sends may … grow without end".
- **Scenario:** a server announces `limits.upload = 2 GiB` and answers every `/f/…` request
  with 2 GiB at full speed. The person clicks "save" on three files, and the process holds
  about 6 GiB of memory before any hash check. The same server's large `limits.upload` also
  raises the cap for honest servers, but only for that server's own downloads.
- **Known gaps?** no.
- **Fix:** run downloads through a semaphore (2 at once, for example) and stream the body to a
  temporary file next to the target while hashing it, then rename it once the hash matches.
  Base the cap on the size named in the signed `meta.files[].s`, not on the server's limit.
- **Test:** a fake server that serves a body larger than the signed size. It should check that
  the download stops at the signed size and that memory stays flat.

### R12-7 — the retry wait goes back to 1 s at every handshake (low)

- **Where:** `up` sets `conn.retry_wait = Duration::from_secs(1)` (`net.rs:1213`). `lost` →
  `retry_later` (`net.rs:1458-1475,1165-1174`).
- **Rule broken:** the doc says "A lost one is tried again after 1, 2, 4 … 30 seconds". This
  holds only for failed handshakes, not for connections that come up and then drop at once.
- **Scenario:** a server completes the handshake and closes straight away, every time. The
  client reconnects every 0.75 to 1.25 s for ever. Each time, `save_server` rewrites and
  fsyncs `server.json` (`store.rs:692`), a full `ready` goes to the window (a rebuild), and any
  voice is joined again.
- **Known gaps?** no.
- **Fix:** reset the wait only after a connection has stayed up for a while (30 s, as the
  voice rejoin already does with `connected_at`). Write `server.json` only when something in
  it has changed.
- **Test:** a fake server that accepts and closes. It should check that the gaps between
  attempts grow to 30 s.

### R12-8 — one fetcher for all servers; one server can starve the others' pictures (low)

- **Where:** a single `Fetcher` serves all servers (`net.rs:955`). Each request may take 60 s
  (`fetch.rs:160`). A request refused because the queue is full is answered `None`
  (`net.rs:1660-1665`), and the window keeps that as `Pic::Missing` until it is pushed out of
  the 400-picture cache (`ui.rs:1141-1151,1946-1966`).
- **Rule broken:** "ends a call or a connection at worst". This is cross-server interference,
  and it is cosmetic.
- **Scenario:** server B lists 300 members, each with a different avatar hash, and answers each
  avatar request with one byte every 50 s. All 4 slots and the 256 places fill with B's
  requests. Avatars and thumbnails of server A are refused, and stay missing for the session.
- **Known gaps?** no.
- **Fix:** give each server its own share (for example, at most 2 running and 64 waiting per
  server), and make a refusal "try later" rather than `Missing`.
- **Test:** a unit test of `Fetcher` with two servers, one of them stalling.

### R12-9 — an upload can be kept going for ever (low)

- **Where:** `fetch.rs:575-600`. A `204` resets `tries = 0`. A `409` with `at` ≤ `len` moves
  back.
- **Rule broken:** "Nothing waits for ever" (core rule 3, which the doc applies to `native/`).
- **Scenario:** the server answers `204`, then `409 {"at":0}`, then `204`, and so on. The
  upload re-sends the same piece for ever, using one of the two upload slots, until the person
  cancels.
- **Known gaps?** no.
- **Fix:** count all tries (or accept only an `at` that moves forward) and set an overall limit
  on sends, for example 2 × size plus a few pieces.
- **Test:** a fake upload endpoint that alternates `204` and `409 at=0`.

### R12-10 — the memory bound for decoding pictures is per decode, not overall (info)

`decode` limits each picture to 8192 pixels a side and 256 MiB (`fetch.rs:191-195`), and runs
under the fetcher's semaphore (the `_turn` lives across `spawn_blocking`, `fetch.rs:158-176`).
Up to 4 decodes, each with a body of up to 64 MiB (`Original`), therefore hold about 1.3 GiB at
once. The doc says "256 MB while decoding". Either say "each" in the doc or allow one decode at
a time.

### R12-11 — tickets and transfer errors are not tied to their server (info)

`Frame::FileTicket` and the `Frame::Error` that `is_transfer` matches are handled without the
`server` they came from (`net.rs:1392-1395,1431-1436`, `ticket(id, …)` at `:2256`). Transfer
ids are random (`new_id`) and are sent only to the server of the upload, so another server
cannot guess them. The bytes always go to `s.upload.server` (`ticket_path`). There is nothing to
exploit today, but it is one check away from R12-2's fix.

### R12-12 — gaps in the doc's inventory (info)

See section 3.

### R12-13 — local storage details (info)

- `write_bytes` renames without an fsync of the directory (`store.rs:669-673`), so a power loss
  can lose the rename. Only local files are affected.
- On Windows, `private()` does nothing (`store.rs:705-713`). `identity.json` relies on the
  profile's ACL. That is acceptable, but the doc says "readable by its owner only".
- `read` checks the length with `metadata` and then reads (`store.rs:630-645`), and `avatar` does
  the same (`store.rs:561-568`). This is a time-of-check/time-of-use gap on the person's own
  files only. `read_up_to` (`store.rs:651`) already shows how to close it.

## 3. Thread and queue inventory against the doc

| Thread or queue | Where | Doc | Server can multiply? |
|---|---|---|---|
| `net` (tokio, current-thread) | `net.rs:621-640` | named | no |
| `decode`, one per watched screen, at most 4 | `net.rs:2966-2977,3315-3330`, `MAX_DECODERS` `:575` | named | no. A track that is replaced briefly overlaps an old thread finishing its frame, so the bound is slightly loose but holds |
| 8 frames before each decoder | `net.rs:3323` | named | no |
| `share`, `share-sound`, `share-links`, `portal`, `pipewire` | `net.rs:3417`, `share_sound.rs:89,122`, `wayland.rs:52,114` | named | **yes, R12-3** |
| `notify` (sync_channel 4) | `desktop.rs:31-48` | named | no |
| `notify-clicks` (32 remembered, D-Bus match queue 16) | `desktop.rs:120-159` | named | no (only peers on the local session bus) |
| `keys`, tray (ksni) | `desktop.rs:333-358,317-328` | named | no. `Desk::start` is called once (`ui.rs:654`) |
| `asks` (unbounded) | `desktop.rs:315` | named as not bounded, person and desktop only | no |
| `updates` 1024 | `net.rs:577,620` | named | no |
| `cmd` (unbounded) | `net.rs:616` | named as not bounded, person only | no |
| side 16, net 64, sealed 64 | `net.rs:920-922` | named | no |
| `picture_tx` (unbounded) | `net.rs:923` | not named | in practice bounded by `QUEUED` = 256 requests in flight |
| `untold` (VecDeque, 256, oldest dropped) | `net.rs:798,987-1001` | **not named** | no, but under pressure it drops statuses (`Status`, `Upload::Done`, `Saved`) as well as notices, so the window can miss an upload that has finished |
| Connect tasks, one per `connect` | `net.rs:1148-1151` | — | no. The person's `Retry` can leave older ones running until the core's timeouts end them (`connecting` is reset at `net.rs:1510`) |
| Upload tasks (`send_pieces`) | `net.rs:2287` | "two at a time and 64 at most" | **yes, R12-2** |
| Download tasks | `net.rs:2592` | "as above" (4 running and 256 waiting) | not bounded, started by the person, **R12-6** |
| tokio blocking pool | many | "decoding pictures and sounds and opening the sound card" | it also reads and writes files (`SaveBytes`, downloads, ephemeral picks, `prepare`) and drops devices. The doc should name these. Nothing a server sends adds to them |
| Ephemeral transfers: 32 in, 64 MB | `net.rs:595-596,2486-2516` | named | no |

## 4. Missing tests

- `native/src/net.rs` has one test (a round trip against the real server,
  `a_file_goes_up_with_a_message_and_comes_back_as_it_was_signed`) and one cap test. No test in
  `native/` plays a hostile server against the worker. There should be a small fake server
  (WebSocket plus HTTP) in `native/tests/`, as `core/tests/hostile.rs` has, with at least:
  - repeated `file_ticket` frames (R12-2);
  - a huge `server.name`, then a restart of `Store` (R12-1);
  - offers that alternate screen slots while sharing (R12-3);
  - a server that stops reading during ephemeral `eph_ack` frames, with a second server still
    served (R12-5);
  - a download larger than its signed size (R12-6);
  - a server that accepts and then closes, to check the backoff (R12-7);
  - stalled avatars on one server while another server's pictures still load (R12-8);
  - an upload endpoint that alternates `204` and `409 at=0` (R12-9).
- `store.rs`: there is no test of a corrupt or oversized `server.json`, of writes from two
  threads at once, or of `settings.json` holding hostile values (for `sane()`).
- `core/tests/hostile.rs` and `damaged.rs`: there is no case for oversized `ServerInfo`
  strings (`name`, `version`, `build`, `icon`).

## 5. Checked and upheld

- Server pinning: the canonical address (`store.rs:273-277`) and `expect_server` from the pin
  (`net.rs:1140`). An unreadable `server.json` refuses the server rather than trusting it
  (`net.rs:1100-1113`). Keys are kept for at most 64 servers, the one not used longest goes
  first (`store.rs:377-380`). The rail holds at most 32 servers, in the store and in the worker
  (`net.rs:1094`).
- Stale connections: the generation number drops what an old connection still says
  (`net.rs:1176-1186`, `Conn::close` `:688-695`). The reader task is aborted on close.
- Backoff on failed handshakes: 1 to 30 s with jitter. Only network, timeout, closed and
  `rate_limited` errors are retried. A claim is tried once (`net.rs:1257-1293`).
- Picture fetches: the hash is checked for thumbnails and originals (`fetch.rs:165-170`). The
  paths are built from hex only, and the name is cut and encoded (`fetch.rs:76-92`, with a
  test). Body caps are 2, 4 and 64 MiB. Decoding has limits on size and allocation, is shrunk to
  the size it is drawn at, runs off the window's thread, and is gated 4 at a time. Only the PNG
  feature of `image` is asked for here (`Cargo.toml:59`).
- Downloads: the hash is checked before writing, and the name is made safe by `safe_name`. The
  target path is the person's choice. Nothing the server names becomes a path.
- Upload tickets: whatever host the server names, the bytes go only to the upload's own server
  (`fetch.rs:530-545`, with a test). The chunk size is clamped to 16 KiB–4 MiB. The answer
  bodies are read up to 4 KiB.
- Ephemeral in: at most 32 transfers and 64 MB, the server's limit and `MAX_BYTES` are applied,
  and everything is freed on end, on loss or on removal (`net.rs:2486-2575`).
- Desktop: notifications are cut to 200 and 400 characters, the markup is escaped, the queue
  holds 4 and drops beyond that, a click is mapped only through the last 32 ids, and nothing
  from a server writes to `asks`.
- `offer.rs`: only a release under `/desktop/` on the same origin is offered, the file name is
  checked character by character, the SHA-256 must be 64 hex characters, the host comes from
  the person's own address, and nothing is downloaded. The slice at `offer.rs:308` is on ASCII
  boundaries. The `noticed` map is bounded in `sane()`.
- Storage: writes go to a temporary file and are renamed (atomic for a single writer), the file
  is fsynced, `identity.json` is 0600 even over an existing file, the directory is 0700, files
  read are capped at 256 KiB, and an unreadable identity is an error, not a reason to make a new
  key. `settings.json` is held to its ranges (`Prefs::sane`). The names of one's own sounds are
  checked by `safe_file` on load. Sounds the person picks are read through `read_up_to`, which
  refuses pipes and devices.
- No `unwrap`, `expect` or unchecked indexing on server data in the six files, outside tests.
  The indexes into `data` in `send_pieces` and `eph_next` are bounded by the code around them.
- The window's thread never waits on the network: commands go out through an unbounded channel
  (the person's own), and updates come in through the bounded one.

## 6. Open questions

1. Should the core bound every string in `ServerInfo` (the root of R12-1)? Then the native
   client and any other core client would not each have to.
2. When the server ends a screen share (`ScreenEnded` without the person asking), should
   `want_share` be cleared, so that only the person can start sharing again (R12-3)? The doc
   says "The screen is the person's", which suggests yes.
3. Is a stall of up to 70 s in the `net` task, caused by one server, acceptable as a known gap,
   or should the worker never await a single server's queue (R12-5)?
4. Should downloads be capped by the size the author signed (`meta.files[].s`) rather than by
   the server's `limits.upload` (R12-6)?
5. `untold` drops the oldest updates past 256, statuses and upload results included. Should
   updates that change state be kept aside, as the game's "finished" and "stopped" lines are?
