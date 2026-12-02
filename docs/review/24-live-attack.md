# Review 24: the running server under hostile clients

Area: does the server, as built and started, keep the promises of
`docs/ARCHITECTURE.md` ("Clients are not trusted", "Abuse resistance", Known
gaps 5, 6, 8, 9, 12, 13) when clients misbehave on purpose? Everything below
was measured against a server started locally in the review container, never
anything external. No production code was changed.

Server at `bef43a4` (main, 2026-12-01), release build (`overflow-checks = true`,
thin LTO), without the web client. Harness: `attack/` (Rust, its own workspace).

## 1. Setup

**Machine.** 4 vCPUs (Intel Xeon @ 2.10 GHz), 16 GB RAM, no swap, Linux 6.18,
rustc 1.97. The harness ran **on the same machine** as the server, over
loopback, so under the heaviest attacks (churn, the 200-member floods) the
two compete for the four cores. Latencies under those attacks are an upper
bound for the server alone. The 25-minute voice run overlapped the first
nine pressure runs (idle to write); it used under 1 % of a core.

**Server flags.** The server's defaults, apart from where it listens and keeps
its data:
`schatter --listen=127.0.0.1:<port> --voice-port=<port> --voice-ip=127.0.0.1 --data-dir=<fresh dir>`
(`--tls-self-signed` added for the TLS scenario). `RUST_LOG` unset, so the
log filter is the shipped `info,str0m=warn,rustls=error`. Each scenario gets a
fresh server and a fresh database. Defaults that matter here: 4096
connections, 64 per address, 120 new connections per address and minute,
8 connections per member.

**Addresses.** The honest member always connects from 127.0.0.1. Every
attacking member binds its own address in 127.1.0.0/16 (`attacker_ip(n)`), so
the per-address limits apply as they would on the internet, and an attacker
with N members has N addresses (which, for IPv6, is a /56 or less).

**The honest member** (`attack/src/probe.rs`) does what a person does: one page
of history (`history`, 50 messages) four times a second, one message a second
(timed until its own `message` echo), and a fresh login every five seconds
(timed until `ready`). Each run first measures 10 s with every attacking
member connected and reading but idle (the "quiet" column), then the attack.

**Server metrics** (`attack/src/srv.rs`): RSS, CPU (utime+stime), threads and
open fds from `/proc/<pid>` every 0.5 s; log size and content before and
after each case (`panicked` is searched for).

**Rerun:**

```bash
attack/run.sh [out-dir] [budgets|noop|malformed|tls|pressure|voice ...]
# default out-dir attack/out; no scenario = all of them (about 75 minutes)
python3 attack/summarize.py <out-dir>      # the table of section 3
# single runs:
target/release/schatter-attack <out> pressure <idle|history|write|upload|slowread|churn|idleconn> <members> <seconds>
target/release/schatter-attack <out> voice <minutes>
```

`run.sh` builds `schatter-server` and the harness, raises `ulimit -n`, and
writes `results.jsonl` (one JSON object per measurement) plus each server's
log. The results of this review are in `attack/results/2026-12-01.jsonl`.

## 2. Findings

| ID | Severity | Title |
|---|---|---|
| R24-1 | medium | HTTP/2 is served on the public port (h2c and HTTP/2 inside TLS), although the docs say "HTTP/1.1 only" |
| R24-2 | medium | `set_name` with the current name and `set_avatar` none-when-none broadcast `member` to every member |
| R24-3 | low | Joining the voice channel one is already in re-broadcasts an identical `voice_state` to everyone who can see the channel |
| R24-4 | low | No-op `read`, `notify_set`, `block` off, `dm_policy` are written and echoed to all of the member's connections; `read` has no budget of its own |
| R24-5 | low | The per-connection stagger of voice restarts (`session % 24`) does not separate people who joined together: both restarted within 0.7 s |
| R24-6 | info | Connection churn from 200 addresses: the limits hold, but the honest p99 goes from 5 ms to 475 ms |
| R24-7 | info | Docs say a voice peer starts "one more [stream] every ten seconds", the code allows one every two |
| R24-8 | info | Slow readers cost far less than the docs fear (about 60 kB per connection, not 8 MB) |

Nothing crashed or wedged. In every scenario the process stayed up, `panicked`
never appeared in the log, and no request an attacker can send added a single
log line (section 4). No budget refilled early on reconnect (section 2,
"What held").

### R24-1 (medium): HTTP/2 is served despite "HTTP/1.1 only"

**What I did.** I sent the HTTP/2 connection preface (`PRI * HTTP/2.0…`) to the
plain-HTTP port (malformed scenario, "http nonsense"), then made a real
request with `curl --http2-prior-knowledge http://127.0.0.1:<port>/api/info`.
With `--tls-self-signed` I opened TLS (ALPN offers only `http/1.1`, and none
was chosen) and sent the preface inside it.

**Result.** In all three cases the server answers with an HTTP/2 SETTINGS frame
(`00 00 18 04 …`), and curl gets `HTTP/2 200` with the server info. Over TLS,
ALPN correctly refuses `h2`, but prior-knowledge HTTP/2 inside the TLS
stream is served all the same.

**Promise.** ARCHITECTURE.md, Abuse resistance, Connections: "HTTP/1.1 only."
`server/src/lib.rs:339-341`: "HTTP/1.1 only: … it keeps HTTP/2's own
denial-of-service surface out of an internet-facing port."

**Cause.** `server/src/lib.rs:342-344` calls `.http1_only()` and then
`server.acceptor(…)` (lib.rs:355/359/363). In axum-server 0.8.0,
`Server::acceptor` builds a new `Server` with `http_version: None`
(`axum-server-0.8.0/src/server.rs:188-196`). With `http_version == None` it
serves with `serve_connection_with_upgrades` (server.rs:313-316), and
hyper-util 0.1.21 documents that `http1_only` "does not do anything if used
with `serve_connection_with_upgrades`" (`hyper-util/src/server/conn/auto/mod.rs:129-135`).
The builder's flag is set but has no effect. HTTP/1's `header_read_timeout`
(lib.rs:346-350) does not apply to HTTP/2 connections either. The TCP-level
limits (`Limited`, the 60 s idle rule in `limits.rs`) still do.

**Suggested fix.** Do not rely on the builder flag. Either refuse the preface
in the acceptor: `Limited` peeks the first bytes (after TLS) and closes on
`PRI * HTTP/2.0`. Or build without hyper-util's `http2` feature, so
`auto::Builder` cannot speak it. Do not simply call `.http1_only()` after
`.acceptor()`: axum-server then switches to `serve_connection` without
upgrades, which would break `/ws`.

**Suggested test** (`server/tests/protocol.rs`): open a TCP connection to the
test server, write the 24-byte HTTP/2 preface followed by an empty SETTINGS
frame, and assert that what comes back is not a SETTINGS frame (`[0,0,_,4]`):
the connection is closed, or answered `HTTP/1.1 400`. Also assert that a
WebSocket still connects, so the fix keeps upgrades.

### R24-2 (medium): two no-op profile requests tell everyone

**What I did.** The `noop` scenario: the member "Actor" (connections A1, A2),
an observer O and the owner. Each request is first sent once so that the
state holds, then sent three more times; the harness collects for 1.2 s what
A1, A2, O and the owner receive, how much the audit log and the server log
grew.

**Result.**

| request (state already holds) | to observer O | to owner | audit / log |
|---|---|---|---|
| `set_name` with the current name | `member`, `member` (third refused: `profile` budget) | `member`, `member` | 0 / 0 |
| `set_avatar {data: null}` with no picture | `member` ×3 | `member` ×3 | 0 / 0 |
| `set_card {data: null}` with no card | nothing (refused by the budget here; the code checks, see below) | nothing | 0 / 0 |

**Promise.** Rule 5: "**What changes nothing tells nobody.** Asking for the
state that already holds … is not broadcast and not logged." CLAUDE.md: "A
request that changes nothing is not broadcast and not logged."

**Cause.** `server/src/ws.rs:1355-1362` (`SetName`) writes and calls
`broadcast_member` unconditionally; so does `server/src/ws.rs:929-937`
(`SetAvatar`). `SetCard` right below (ws.rs:940-953) does it right:
`db.set_card` returns whether anything changed (`server/src/db.rs:779-789`),
and only then is it broadcast. The cost is bounded by the `profile` budget
(3, then 0.2/s): about 12 `member` frames per member per minute to every
connection on the server. So this is a broken rule, not a flood.

**Suggested fix.** Give `set_user_name` and `set_avatar` (db.rs:729, 749) the
`set_card` shape, returning `Result<bool>`, and broadcast only on `true`. Also
compare after `clean_name`, since the stored name is the cleaned one.

**Suggested test.** `noop_profile_requests_tell_nobody`: Mia sets her name to
"Mia" (already hers) and her picture to none (she has none); Olivia, online,
receives no `member` frame within a second (`recv_t` must time out), then a
real rename still reaches her.

### R24-3 (low): re-joining the same voice channel re-broadcasts `voice_state`

**What I did.** As in R24-2: `voice_join` into the lounge, then three more
`voice_join` into the same channel from the same connection.

**Result.** Each one sends a `voice_state` identical to the last (not muted,
no screen, no viewers) to every connection that may see the channel. O, who
was not in voice, received three; so did the owner and the actor's other
connection.

**Cause.** `server/src/app.rs:1083-1160` (`voice_join`) always ends with
`broadcast_channel(…VoiceState…)`, also when `previous` was the same session in
the same channel. The re-join is not a pure no-op: the engine is told
`Leave`/`Join` and a new offer is negotiated, so the joiner's state does change.
What the others are told doesn't, unless the old state was muted or sharing,
which a re-join resets. Bounded by the `voice` budget (10, then one per 10 s).

**Suggested fix.** In `voice_join`, when `previous` is in the same channel and
its state equals the fresh one (not muted, not deafened, no screen, same
`gagged`/`listen_only`), skip the `broadcast_channel`.

**Suggested test.** Mia joins the lounge, then sends `voice_join` again with
the same offer; Olivia (not in voice) receives one `voice_state`, not two.

### R24-4 (low): no-op settings write and echo to one's own connections; `read` is unbudgeted

**Result** (same scenario). Each of these, sent when it changes nothing,
answers with a frame to **all** of the member's connections and writes the
database. Nobody else is told.

| request | frames to own connections | budget |
|---|---|---|
| `read` same seq, or an older one | `read` ×3 to A1 and A2 | `requests` only (30/s) |
| `notify_set` same level, or default when default | `notify` ×3 | `prefs` |
| `block {on: false}` for someone not blocked | `dm_settings` ×3 | `prefs` |
| `dm_policy` same | `dm_settings` ×3 | `prefs` |

Already silent, as promised: reacting twice, un-reacting what isn't there,
`dm_archive` twice, `case_wear` none, `table_join` twice from the same
connection, `table_leave` not seated, `voice_leave`/`screen_stop`/`screen_watch`
off when not, `voice_state` same, every owner action that states what holds
(role, server name, channel name, voice mute off, unban, tables on, timeout
none: all refused, **no audit entry**), unknown channels (`not_found` to the
sender only).

**Cause.** `server/src/ws.rs:1312-1317` (`Read`) calls `db.set_read`, an
`INSERT … ON CONFLICT DO UPDATE SET seq = MAX(seq, excluded.seq)`
(`db.rs:1465-1479`), and always `send_to_user`. Same shape in `NotifySet`
(ws.rs:1319-1331) and in `Block`/`DmPolicy`. With 8 connections, one member
can make the server do 30 writes and 240 frames a second this way, all to
themselves, which costs the server's single turn.

**Promise.** Rule 5 says "tells nobody". These tell only the member's own
devices, so this is a matter of reading the rule. The unbudgeted write in
`read` is the more concrete part.

**Suggested fix.** Have `set_read` return whether the stored seq moved, and
send `read` only then. The same for `set_notify_pref`. Optionally put `read`
on `prefs`.

**Suggested test.** Mia sends `read` for a seq she has already read; her
second connection receives no `read` frame within a second.

### R24-5 (low): restarts of voice connections that joined together are not spread out

**What I did.** The `voice` scenario, 25 minutes: two members ("stayers") with
real WebRTC connections (str0m, ICE, DTLS) sit in the lounge. A third one
joins with a real connection, waits for ICE, leaves, and joins again whenever
the `voice` budget allows.

**Result.** Both stayers were sent `voice_closed {reason: "renegotiate"}` at
t = 1153.8 s and t = 1154.5 s, with 126 and 127 m-lines. The two stayers had
consecutive session ids, because ids come from a counter (`app.rs:616`), so
`MAX_LINES - session % 24` (`server/src/voice.rs:1498-1504`) gave them
thresholds one line apart. One line is one join, which is 10 s of the
attacker's budget. They still fell 0.7 s apart.

**Promise.** voice.rs:1498: "Not the same number for everyone: connections that
began together would otherwise all start over at the same moment." They began
together and started over together.

**Suggested fix.** Spread by a hash of the session (or a random offset drawn at
join), not `session % 24`. That spreads people who joined together over up to
24 joins, about 4 minutes of churn.

**Suggested test.** A unit test in `voice.rs`: the thresholds of sessions
`n..n+8` are not consecutive. A protocol test is impractical, since it takes
twenty minutes.

### R24-6 (info): connection churn from many addresses

**What I did.** `pressure churn N 30`: N tasks, each from its own address,
loop as fast as they can over a bare TCP connect/close, a WebSocket that says
`hello` and closes, and a full login of their member.

**Result.** 1.16 M (N = 50) and 1.02 M (N = 200) attempts in 30 s; 66 % were
refused by the per-address limit (120 a minute). Nothing was logged, and RSS
did not grow (15 → 16 MB, 20 → 21 MB). The server used 1.2–1.3 cores. The
honest member: p50 2.5 → 3.8 ms, but p99 52.7 ms (N = 50) and **474.6 ms**
(N = 200), login p99 104 ms. The limits hold. What remains is the cost of
accepting and refusing at this rate, from many addresses, by people who need
no invite (two of the three loops). The harness itself was busy on the same
4 cores, so the p99 is an upper bound.

**Docs.** Known gap 9 covers holding connections from many addresses, not
churn. Suggest one sentence there: refusing costs too, and only a firewall or
SYN-level rate limit in front helps.

### R24-7 (info): voice stream rate in the docs

ARCHITECTURE.md, Voice: "A peer starts 32 streams at once and one more every
ten seconds." `server/src/voice.rs:349-350`: `NEW_STREAMS_AT_ONCE = 32.0`,
`NEW_STREAMS_PER_SECOND = 0.5`, which is one every **two** seconds. The comment
above it reasons with "a screen share three, and a share may be started every
ten seconds" (0.3/s). One of the two should change.

### R24-8 (info): slow readers are cheap

**What I did.** `pressure slowread N 90`: N members × 8 connections with a 4 kB
receive buffer. They never read and say `active` every 20 s. Twenty writers
send 4 kB messages with 4 kB `meta` as fast as `messages` allows (about
600 MB went out to the readers that did read).

**Result.** RSS 16 → 66 MB with 800 such connections (N = 100), about 60 kB
each. Every one of them was closed after **60.0–60.4 s** (the "takes nothing"
clock, `limits.rs:250-262`), not by the 8 MB cap. Queued broadcast frames are
one shared `Arc<str>` (`app.rs:61-69`), so the per-connection 8 MB is
counted, not held: Known gap 12's "eight times 8 MB kept for them" holds only
for frames unique to a connection (`ready`, answers), and asking stops at
1 MB (`MAX_UNREAD_TO_ASK`). The honest p99 stayed at 10–44 ms.

### What held (no finding)

- **Budgets across reconnects** (`budgets` scenario). There were 12 budgeted
  requests (`messages`, `reactions`, `profile`, `prefs`, `reads`, `pokes`,
  `new_dms`, `voice`, `actions`, `tables`, `cases`, `uploads`). For each, a fresh
  member used it up on one connection (cap + 3 sent, exactly 3 refused), then
  reconnected 5 times and asked once each time. Accepted after reconnect was
  never more than the refill over that time (e.g. `profile` 0 of 5, `voice`
  0 of 5, `new_dms` 0 of 5, `messages` 4 of 5 against an allowed 6). In the
  second mode, eight parallel connections of one member each asked for the
  whole budget at once. Accepted was within cap + refill for every budget:
  `messages` 8 of 64 sent, `profile` 3 of 24, `pokes` 3 of 24, `new_dms` 5 of
  40, `voice` 10 of 80, `cases` 21 of 160, `actions` 36 of 240 over 10 s
  (allowed 40). `logins`: 19 of 40 rapid reconnects accepted (20 at once, one
  used to join). `requests`: 2400 malformed frames on 8 connections got 210
  answers in 5.0 s, against 60 + 30 × 5 = 210 allowed; 2000 pings got pongs at
  89, then exactly 30 per second. No budget refills early; more connections are
  not more of anything.
- **Uploads** are refused beyond 4 open tickets per member (`files.rs:17`),
  with the code `rate_limited`.
- **Tables** that are off are refused before the `tables` budget is taken: cheap,
  and fine.

## 3. Measurements

Honest member's requests (history page and message echo together), p50/p99,
first with everyone connected and idle, then under attack. Login is timed to
`ready`. All runs are 30 s, slowread 90 s, idleconn 60 s; `log bytes` is what
the server logged during the attack.

| attack | members | server RSS start → peak → 15 s after (MB) | CPU mean / peak (% of a core) | fds peak | honest p50 / p99 (ms), quiet → attack | honest login p50 / p99 (ms) | attacker: sent / rate-limited / dropped by server | alive, log bytes |
|---|---|---|---|---|---|---|---|---|
| idle | 10 | 14 → 14 → 14 | 0 / 1 | 30 | 0.8 / 1.8 → 1.0 / 3.3 | 3.3 / 3.6 | — | yes, 0 |
| idle | 50 | 14 → 15 → 15 | 1 / 1 | 70 | 0.8 / 2.8 → 1.0 / 5.1 | 3.6 / 3.9 | — | yes, 0 |
| idle | 200 | 20 → 20 → 20 | 1 / 3 | 220 | 0.8 / 3.9 → 1.1 / 8.8 | 4.2 / 6.5 | — | yes, 0 |
| history (30/s each, 2000 msgs of 4 kB) | 10 | 21 → 24 → 19 | 14 / 23 | 30 | 1.8 / 3.2 → 1.8 / 14.8 | 3.8 / 5.4 | 9100 / 6510 / 0 | yes, 0 |
| history | 50 | 22 → 36 → 26 | 52 / 100 | 70 | 1.7 / 4.7 → **22.2 / 44.0** | 27.6 / 35.1 | 45500 / 32548 / 0 | yes, 0 |
| history | 200 | 28 → 85 → 84 | 120 / 122 | 221 | 1.8 / 5.8 → **174.8 / 374.0** | **178.8 / 188.7** | 181902 / 0 / 0 | yes, 0 |
| write (4 kB + 4 kB meta, 3/s against 2/s) | 10 | 13 → 18 → 18 | 2 / 3 | 30 | 0.8 / 2.1 → 2.5 / 5.5 | 4.3 / 5.9 | 910 / 240 / 0 | yes, 0 |
| write | 50 | 14 → 27 → 24 | 9 / 13 | 70 | 0.8 / 3.0 → 2.5 / 13.2 | 4.2 / 5.5 | 4550 / 1200 / 0 | yes, 0 |
| write | 200 | 20 → 33 → 30 | 69 / 101 | 220 | 0.8 / 4.7 → 4.1 / **179.0** | 5.1 / 5.8 | 18200 / 4800 / 0 | yes, 0 |
| upload (2 MB files, 512 kB pieces) | 10 | 14 → 21 → 19 | 7 / 124 | 32 | 0.8 / 2.1 → 1.0 / 11.0 | 3.4 / 3.6 | 903 / 563 / 0 | yes, 0 |
| upload | 50 | 15 → 48 → 41 | 36 / 166 | 117 | 0.8 / 2.4 → 1.2 / **317.6** | 3.2 / 41.9 | 4055 / 2205 / 0 | yes, 0 |
| slowread (8 conns each, never read; 20 writers) | 10 | 13 → 32 → 30 | 6 / 30 | 120 | 0.8 / 1.6 → 2.4 / 10.1 | 3.5 / 4.7 | 5413 / 1673 / 80 | yes, 0 |
| slowread | 50 | 15 → 47 → 44 | 10 / 59 | 440 | 0.8 / 2.3 → 2.4 / 10.4 | 4.1 / 4.9 | 5346 / 1644 / 400 | yes, 0 |
| slowread | 100 | 16 → 66 → 64 | 12 / 98 | 840 | 0.8 / 2.5 → 2.5 / 44.1 | 4.0 / 5.9 | 5340 / 1641 / 800 | yes, 0 |
| churn (TCP / hello / login, as fast as possible) | 50 | 15 → 16 → 16 | 119 / 161 | 95 | 0.8 / 6.9 → 2.5 / 52.7 | 6.8 / 7.5 | 1.16 M connects, 767 k refused | yes, 0 |
| churn | 200 | 20 → 21 → 21 | 131 / 171 | 220 | 0.8 / 5.5 → 3.8 / **474.6** | 19.2 / 103.7 | 1.02 M connects, 661 k refused | yes, 0 |
| idleconn (8 idle member conns + 70 slowloris per address) | 100 | 16 → 84 → 74 | 3 / 49 | **4114** | 0.9 / 3.8 → 1.3 / 12.4 | 4.8 / 7.1, **2 of 12 logins refused** | 7800 connects, 327 refused | yes, 0 |
| voice churn (section 4), 25 min | 1 + 2 stayers | 16 → 22 → 21 | 0.6 | — | — | — | 159 joins, 1442 refused | yes, 0 |

Volumes: the history flood delivered 0.5 / 2.7 / 8.1 GB of pages in 30 s at
10 / 50 / 200 members; the write flood fanned out 56 MB / 1.4 GB / 22.5 GB; the
upload flood stored 0.6 / 3.5 GB. RSS came back to within a few MB of the start
in every case but history 200 (84 MB, SQLite's page cache).

## 4. Known gaps confirmed or measured differently

- **Gap 5 and 12 (one turn; requests wait for each other): confirmed, and
  measured worse than the documented figure.** The gap says: "32 accounts asking
  for the largest pages of history and writing as fast as their budgets allow:
  … 2 ms at the median and 27 ms at the 99th percentile … A few hundred such
  accounts would be felt." Measured here, history only: 50 accounts give
  22 / 44 ms (login 28 ms), 200 give **175 / 374 ms** (login 179 ms). At 200 the
  server is pinned at 1.2 cores out of 4: the turn is the bottleneck. Not one of
  the 181 902 history requests was refused by `reads`, because the sum of the
  members' budgets (200 × 8 pages/s ≈ 320 MB/s) is above what one turn can
  serve. Per-member budgets don't bound the total. Writes at full budget: 200
  members, p99 179 ms. Uploads: 50 members (3.5 GB in 30 s), p99 318 ms and login p99 42 ms; I
  did not trace which part of an upload holds the honest member up (the
  turn for `file_begin`, or CPU and disk for hashing and writing, which peaked
  at 166 %). Suggest adding these numbers to gap 12, and
  considering a server-wide budget for `reads` or reading history outside the
  turn (reads need no ordering against writes beyond what SQLite gives).
- **Gap 6 (`ready` lists everyone).** Not reached with 200 members: login stayed at
  4–6 ms when idle. The large `ready` numbers of gap 12 (6000 members) were not
  attempted.
- **Gap 8 (limit counts addresses, proxy).** Not tested; no proxy in front.
- **Gap 9 (many addresses hold every connection): confirmed.** 100 addresses × 64
  (the per-address cap) filled `--max-connections` 4096 (fds peak 4114).
  Slowloris connections were closed after 5.5 s on average (header timeout 10
  s; those refused at the cap close at once). 2 of the honest member's 12
  logins during that minute were refused. 64 addresses are enough to do it.
  Holding the connections cost 60 MB of RSS (about 15 kB a connection).
- **Gap 13 (voice tracks never given back): confirmed with the documented
  numbers.** One member going in and out as fast as `voice` allows (10, then
  0.1/s) got exactly 159 joins in 25 minutes (10 + 0.1 × 1500 = 160) and 1442
  refusals. Each join added one m-line to each stayer (3 per 30 s, from 14 at
  30 s to 125 at 1141 s). At **1154 s (19.2 min)** both stayers were sent
  `voice_closed "renegotiate"` at 126 and 127 lines, rejoined, and started
  again from 3. "About every twenty minutes" is right. See R24-5 for the
  stagger. Server CPU 0.6 %, RSS 16 → 22 MB, nothing logged.
- **"Malformed TLS handshakes are not logged": confirmed.** 3000 garbage
  handshakes (HTTP on the TLS port, truncated ClientHellos, 16 kB records,
  alerts, random bytes) from 200 addresses added 0 log lines.
- **"No input ends the server": confirmed for everything tried.** Before login:
  not JSON, `auth` before `hello`, a 300 kB nonce, a 400 kB frame, JSON nested
  100 000 deep, invalid UTF-8. After login: one byte over 354 kB, 2 MB, nesting
  100 000 and 127 deep, `1e999`, `u32::MAX`/`i64::MIN`/`i64::MAX` in every
  numeric field, 20 000 ids in `members_get`/`messages_get`, `file_begin` of
  `u64::MAX` bytes, `eph_piece` at `u64::MAX`, 300 kB `table_send`/`set_avatar`/
  `act`/`block`, a 32 kB garbage offer, an unasked 128 kB `voice_sdp`, NUL and
  RTL marks in `t`, duplicate keys, a second `hello`, 20 000 continuation frames,
  2000 pings, 2 s of 100 kB binary frames. Fifty rounds of voice signalling
  nonsense (`voice_sdp` junk, 30-fold video lines, `screen_start`/`screen_watch`
  of oneself) left voice answering. HTTP nonsense (garbage method, 100 kB path,
  1 MB header, a WebSocket upgrade without a key, a `PUT` of 999 999 999 bytes
  to no ticket, `..` paths) got 400/404/414/431. The server answered after
  every case, never panicked, logged nothing. Oversized frames close the
  connection. Everything else is refused in a frame or ignored.
- **"What changes nothing tells nobody": broken in two places (R24-2), loosely in
  two more (R24-3, R24-4).** The audit log gained no entry from any no-op
  action, and no no-op added a log line.

## 5. Open questions

1. R24-1: was HTTP/2 ever refused? `http1_only()` looks like it worked when it
   was written. Was it axum-server's `acceptor()` resetting `http_version` that
   changed? A regression test (suggested above) would catch the next one.
2. Should rule 5 cover the member's own other devices (R24-4)? The text says
   "tells nobody". The code treats one's own devices as nobody else.
3. Gap 12: is a server-wide cap on `reads` wanted? Or should history be read
   outside the turn? At about 50 history-flooding members the honest member
   already waits 20 ms for everything, logins included.
4. The churn and 200-member figures were measured with the attacker on the
   same 4 cores. Is a run from a second machine worth doing before the numbers
   go into the architecture document?
5. Gap 13: the restart costs each stayer a renegotiation and a moment of
   silence. With 50 people in a channel and the stagger fixed (R24-5), would
   the restarts then be spread so thin that they are worse, more often a
   blip for someone, than all at once?
