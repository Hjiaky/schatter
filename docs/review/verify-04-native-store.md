# Verification 04: native `server.json` and `file_ticket` (R12-1, R12-2, R12-4)

Verification pass over three findings of [12-native-net.md](12-native-net.md)
(README "Fix first" #5). The aim was to prove each one wrong; a finding is
called confirmed only if it was reproduced end to end. Nothing was fixed.

| ID | Review said | Verdict | Severity now |
|---|---|---|---|
| R12-1 | high | **CONFIRMED**, recovery overstated | high |
| R12-2 | high | **CONFIRMED**, measured | high |
| R12-4 | medium | **CONFIRMED**, and worse than stated: the torn file is permanent | medium (borderline high) |

## How it was run

The first reviewer could not build `native/`. Here it builds once the
libraries `native/README.md` lists are installed:

```bash
apt-get install -y build-essential cmake pkg-config libxkbcommon-dev libxkbcommon-x11-dev \
    libwayland-dev libvulkan-dev libfontconfig-dev libxcb1-dev libasound2-dev \
    libpipewire-0.3-dev clang
cd native && cargo build --tests --locked      # Finished in 4m 18s; Cargo.lock untouched
```

`native/` has no library target, so a file under `native/tests/` cannot reach
`net` or `store`. The reproductions are in `native/tests/verify_store/mod.rs`
(a subdirectory, so Cargo does not take it for an integration test) and
`src/main.rs` includes it under `#[cfg(test)]` (4 lines). They drive the real
`net` thread (`net::start`, as the existing `a_file_goes_up_with_a_message…`
test does) against a real `schatter-server`, without a window. Every test
asserts what *should* hold and is `#[ignore = "open: R12-n"]`:

```bash
cd native
RUST_BACKTRACE=0 cargo test --locked --bin schatter-native verify_store -- --ignored --nocapture --test-threads=1
```

`cargo test` without `--ignored` reports `0 passed; 0 failed; 6 ignored`;
`cargo fmt` and `cargo clippy --bin schatter-native --tests` are clean.
Not run: `./e2e.sh` and `./interop.sh` (no display stack was set up; nothing
in them touches these paths beyond what the tests above drive).

## R12-1: a server's name locks every server out — CONFIRMED

**No bound anywhere on the client side.** `core/src/wire.rs:426-451`:
`ServerInfo.name: String`, no length; nothing in `core/src/session.rs` or
`state.rs` cuts it (grep for `truncate`/`chars().take` finds only channels,
DMs, log pages and the identity's own name). The only limit is the 16 MiB
frame (`session.rs:121`). The honest server bounds its name
(`MAX_SERVER_NAME_LEN`, `server/src/proto.rs:269`), but a server that is not
honest is not held by that. `net.rs:1194-1203` (`up`) copies
`ready.server.name` into `Saved` and calls `save_server`, which writes it with
no size check, although `read` refuses anything over `MAX_FILE` = 256 KiB.

**Reproduction** (`r12_1_a_long_server_name_does_not_lock_out_every_server`):
an honest server and a hostile one (a real server whose stored `server_name`
was set to 300 KiB in its database before it started: what its operator can
do). First run: connect to the honest one, then once to the hostile one.
Second run: a new `Store` and `net` thread on the same directory, as a new
start of the program.

```
R12-1: the hostile server's name: 307200 bytes
R12-1: server.json after the first run: 307677 bytes (MAX_FILE is 262144); honest key in it: true
R12-1: second start: list() = []
R12-1: second start: active() = None
R12-1: second start: pin(honest) = Err(".../me/server.json: too large to be what it should be")
R12-1: second start: connecting to the honest server: Some("failed: .../me/server.json: too large to be what it should be")
R12-1: server.json after the second run: 307677 bytes, honest key still in it: true
```

The store alone (`r12_1_store_saves_what_it_cannot_read_back`, 1 MiB name):
`save_server` → `Ok(())`; then `list()` is empty, `pin(a)` and every later
`save_server` are `Err("…too large to be what it should be")`.

**What exactly happens on the next start.** The rail is empty and no server
is connected (`net.rs:1039` iterates an empty `list()`); `active()` is `None`,
so the window asks for a server as on a first start. No message says why:
`list()` swallows the error. Only when the person adds a server (any server,
including ones they had) do they see `Failed: …server.json: too large to be
what it should be`, which, unlike the parse error, does not say "remove it
to start over". It stays so on every start.

**Where the review overstated.** The pins are not lost by the attack: the
file is intact and every key is still in it. Deleting the file loses them
all, as the review says, but shortening the name in the file by hand keeps
them. The program offers neither.

**Fix.** Both places:
- **core**: cut `ServerInfo.name` (and `version`, `build`, `icon`) to fixed
  lengths when `ready` and `server` frames are taken in, as is already done
  for cards; plus a `core/tests/hostile.rs` case and a `damaged.rs` line.
  Every client of the core gains from it.
- **native**: `save_servers` refuses to write more than `MAX_FILE` (so the
  store never writes what it cannot read back), and `Saved.name` is cut to
  the 64 characters `ui.rs:253` shows, without control characters. The
  core's bound alone is not enough: 64 servers × any bound the core picks
  must stay under `MAX_FILE`, and the store should not depend on that.

**Guarding test.** Both R12-1 tests above, with the ignore removed.

## R12-2: repeated `file_ticket` frames multiply uploads and memory — CONFIRMED

**Code.** `net.rs:1392-1395` passes every `Frame::FileTicket` to `ticket`.
`ticket` (`net.rs:2256-2300`) finds the `Sending` by transfer id, sets
`asked_at = None` without checking that a ticket was awaited, clones
`prepared.data` (a `Vec<u8>`) and spawns `fetch::send_pieces`. Nothing marks
the ticket as taken, so the next frame with the same id matches again.

**Reproduction** (`r12_2_repeated_tickets_start_one_upload`): a real server
(`--max-upload-mb=200`) behind a small proxy that sends every server→client
WebSocket text frame containing `"file_ticket"` N times and holds every
`PUT /api/upload/…` open (counting them), so each upload task stays alive with
what it holds. A 100 MiB file is uploaded through `Cmd::Upload`. RSS is the
test process's `VmRSS`.

```
R12-2: 1 ticket frame(s) for one 100 MiB file: 1 upload task(s) under way, RSS 55 MiB -> 256 MiB (+201 MiB)
R12-2: 16 ticket frame(s) for one 100 MiB file: 16 upload task(s) under way, RSS 56 MiB -> 1757 MiB (+1701 MiB)
```

That is 100 MiB per repeated frame of about 150 bytes, plus the prepared copy:
linear, with no end. 1000 frames for a 100 MiB file are ~100 GB: the process
is killed, with every server and the call. The upload's size limit does not
help: it is the server's own `limits.upload`. The only condition is that the
person uploads a large file to that server.

**Fix (native).** In `ticket`, take a ticket only while one is awaited and
only for the part asked: `let Some(_) = s.asked_at.take() else { return };`
and match `id` against `s.thumb` when `part == 1`, `s.file` when `part == 2`;
also require that it came from `s.upload.server` (R12-11). Hold
`Prepared::data` as `Arc<[u8]>` so a task shares the bytes instead of copying
them. The core may drop repeats too, but the native check is the one that
matters: a server can send a second, different-looking ticket just as well.

**Guarding test.** `r12_2_repeated_tickets_start_one_upload` (asserts one
upload under way and < 400 MiB growth); `r12_2_baseline_one_ticket` passes
today and should keep passing.

## R12-4: `server.json` changed from two threads without a lock — CONFIRMED, worse

**Code.** `Store` has no lock around read → change → write of `server.json`
(`store.rs:349-467`). The window thread calls `set_active` (`ui.rs:917`, from
`go_to`); the `net` thread calls `save_server`, `add`, `unpin`, `remove`
(`net.rs:1200,1488,1497,1522`). All write through `write_bytes`, which uses the
fixed `server.tmp` opened with `truncate` (`store.rs:669-673`). The overlap is
not exotic: at a start with `--address` (an invite link), `started`
(`ui.rs:822-833`) sends `Cmd::Connect`, whose handler calls `store.add`, and at
once calls `go_to` → `set_active`; at the same start every server in the rail
comes up and calls `save_server`.

**Lost pins** (`r12_4_two_threads_lose_neither_pins_nor_the_file`; the window
thread switching between two servers 2000 times while the net thread saves 40
new servers): two runs lost **14 and 21 of 40** pins, and 13–24 writes failed
with `server.json: No such file or directory` (one thread's `rename` finds
`server.tmp` already moved by the other). A lost pin means the next visit to
that server takes any key (trust on first use again), without the "changed"
warning.

**Torn file** (`r12_4_a_shared_temporary_file_can_tear_server_json`; two
writers of different lengths): in **20 of 20** rounds `server.json` was left
unparseable. Both writers write into the same inode, a shorter text over a
longer one:

```
R12-4 torn: tail of the file left: "…\"https://s.org\"\n  ],\n  \"active\": null\n}ll\n}"
R12-4 torn: errors seen by the writers: {"not readable (torn JSON)": 10931, "rename: No such file": 118}
R12-4 torn: rounds of 20 that ended with server.json unreadable: 20
```

The review called this a window that needs a crash. It does not: once torn,
every later write starts by reading the file, fails, and so never repairs it.
The result is R12-1's lockout ("not readable; remove it to start over") from
a race alone. The test is far denser than real use, so how often it happens in
real use is not measured; the start-up overlap above makes it possible on
ordinary starts, and a hostile server can widen the window (R12-7 reconnects
once a second; a name just under `MAX_FILE` makes every write slow).

**Fix (native).** A `Mutex` in `Store` held across every read-change-write of
`server.json` (`save_server`, `add`, `remove`, `unpin`, `set_active`), and a
temporary name unique per write (`server.json.<pid>.<counter>.tmp`) in
`write_bytes`, for every file. Optionally fsync the directory after the
rename (R12-13).

**Guarding test.** Both R12-4 tests above, with the ignore removed.

## Summary for the README

- R12-1 confirmed; the lockout is silent at start (empty rail, no message)
  and permanent; pins survive in the file but the program cannot use them.
  Bound in core *and* refuse oversize writes in native.
- R12-2 confirmed: +100 MiB per repeated ticket frame, measured to 1.7 GiB
  with 16 frames.
- R12-4 confirmed and upgraded in effect: a race alone tears `server.json`
  permanently (20/20 rounds in the stress test) and loses pins (14–21 of 40).
