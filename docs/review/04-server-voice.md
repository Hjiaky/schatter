# Review 04: server voice and SFU — gap report

Reviewed at `main` (as cloned for this review). This document changes no
code. Line numbers refer to that revision.

## 1. Scope

- `server/src/voice.rs`: the engine (str0m, one UDP socket, own thread).
- `server/src/media.rs`: read in full. It is the upload sniffer
  (picture and sound formats), not voice media. It is listed in section 4 only.
- The voice signalling in `server/src/ws.rs`: `voice_join`, `voice_sdp`,
  `voice_leave`, `voice_state`, `screen_start`, `screen_stop`,
  `screen_watch`, the `voice_mute` and `voice_kick` actions, and `resync`.
  Also the glue in `server/src/app.rs` (`voice_*`, `screen_*`,
  `on_voice_event`, `Hub::watch`), because every request goes through it.
- `server/tests/rtc.rs`, plus the voice tests in `server/tests/protocol.rs`
  and the unit tests in `voice.rs`.
- Measured against `CLAUDE.md`, `docs/ARCHITECTURE.md` → "Voice",
  "Screen sharing", "Clients are not trusted", "Abuse resistance" and
  Known gaps 3 and 13.

## 2. Findings

| ID | Sev | Where | Summary | Known gap? |
|----|-----|-------|---------|------------|
| R04-1 | medium | `app.rs:270-274`, `ws.rs:2042-2050` | A moderator's voice mute lives only in memory. Every restart lifts it. | no |
| R04-2 | medium | `app.rs:1253-1279` | A member's own `muted` flag is not enforced. A client can be shown as muted to everyone while its microphone is still forwarded. | no |
| R04-3 | low | `ws.rs:1418-1435`, `app.rs:1281-1306`, `voice.rs:786-791`, `1474-1505` | Restarting a share adds a new video+audio line on every watcher. That resets every watcher's connection about 4–5× faster than the join churn that gap 13 admits. Each restart also re-broadcasts a `voice_state` that has not changed. | partly 13 |
| R04-4 | low | `voice.rs:940-953`, `1211-1228` | The per-peer stream (SSRC) allowance is spent on the unauthenticated RTP header. Someone who forges a participant's source address can use it up and stop that participant from starting a screen share. | no (related to 13) |
| R04-5 | low | `ws.rs:1393-1405`, `app.rs:1329-1334`, `budget.rs:87-89` | `voice_sdp` has no voice budget, although `budget.rs` says `voice_signal` covers it. Each frame copies up to 128 kB into the engine's unbounded command queue before the engine checks for a pending offer. | no |
| R04-6 | low | `ws.rs:1377-1391`, `app.rs:1083-1162` | A `voice_join` whose offer is not SDP is announced to the channel as a join, then as a leave. It also ends the member's other voice connection. | no |
| R04-7 | low | `ws.rs:552-568` | `resync` returns early on any database error for one user and skips `voice_reconcile`. Someone can then stay in a channel they can no longer see. | no |
| R04-8 | info | `voice.rs:950-953`, `1036-1041` | `takes_stream` and `Peer::takes` (str0m `match_params`) run outside `contain`. A library panic there would reset everyone's voice, not one connection. | no |
| R04-9 | info | `ws.rs:2042-2050` | `voice_mute` does not check that the moderator can see the target's channel (`voice_kick` does). The answer "Nothing to change" tells a moderator whether someone else already muted that member. | no |

### R04-1 — A moderator's mute is forgotten on restart

- **Severity:** medium
- **Where:** `server/src/app.rs:270-274` (`gagged: HashSet<String>`, with a
  `ponytail` comment saying so). It is set in `voice_gag` (`app.rs:1164`),
  read in `voice_join` (`app.rs:1094`), and decided by `voice_mute` at
  `ws.rs:2042-2050`.
- **Rule broken:** "Decide authority at every request from the database,
  never from what the client says or what held when it connected." Also:
  "Say so plainly when a gap is left open, and list it under 'Known gaps'".
  The gap is noted only in a code comment, not in the architecture
  document.
- **Scenario:** a moderator mutes someone who is shouting in voice. The
  server restarts, which every update does, or the operator restarts it for
  any other reason. The muted member rejoins with `gagged: false` and is
  heard again. The audit log still shows the mute as given and never lifted.
- **Known gap:** no.
- **Suggested fix:** store the mute in the database, as the comment itself
  suggests: a `voice_muted` column next to `muted_until`. `voice_mute`
  writes it in the same `commit` as the audit entry. `voice_join` and
  `voice_gagged` read it per request.
- **Suggested test:** in `protocol.rs`, mute a member, restart the test
  server on the same database, rejoin, and expect `voice_state.gagged ==
  true`. If the tests cannot restart a server, a db-level test plus a
  rejoin test (mute, leave, join, still gagged) instead.

### R04-2 — A member's own mute is not enforced

- **Severity:** medium
- **Where:** `server/src/app.rs:1253-1279`. `voice_set_state` stores
  `muted` and broadcasts it, but tells the engine only `SetDeafened`
  (`app.rs:1267-1268`). The engine's `propagate` drops audio only for
  `gagged` (`voice.rs:1006`).
- **Rule broken:** "Do not pass on what would mislead or break an honest
  client."
- **Scenario:** a client sends `{"t":"voice_state","muted":true,
  "deafened":false}` and keeps sending Opus. Everyone in the channel sees
  a muted icon next to them and still hears them. An honest client that
  hides the "speaking" ring for muted people shows no one speaking, so the
  voice cannot be traced to a person in a full channel. The reverse is
  also possible: a client says it is unmuted while sending nothing.
  That case is harmless.
- **Known gap:** no.
- **Suggested fix:** have the engine drop what a self-muted peer sends.
  Either send `SetGagged { gagged: silenced || muted }`, or add a
  `muted` flag to `Peer` and check it next to `gagged` in `propagate`
  (`voice.rs:1006`) for `Kind::Voice` only. A muted person may still share
  a screen.
- **Suggested test:** in `rtc.rs`, with two Rust peers, peer A sends
  `voice_state muted:true` and keeps sending its melody. Expect B to hear
  nothing, and to hear it again after `muted:false`.

### R04-3 — Restarting a share grows every watcher's connection

- **Severity:** low
- **Where:**
  - `ws.rs:1418-1435`: `screen_start` is not refused while a share runs.
  - `app.rs:1281-1306`: on a start the viewers are kept ("a share that
    starts again keeps who watches"), and `voice_state` is broadcast even
    when nothing in it changed.
  - `voice.rs:786-791`: `restart` is set, the share closes and opens again.
  - `voice.rs:1438-1456`, `1474-1505`: while the share is not `Open`,
    each watcher's `ScreenVideo` and `ScreenAudio` tracks go `ToStop`. When
    it opens again, new `TrackOut`s are added at weight 4 + 1. `lines` only
    grows (`MAX_LINES`).
- **Rule broken:** "Put whatever is stored, fans out or costs work on a
  budget". The budget exists (`voice`: 10 at once, then one every 10 s),
  but the cost per token is five times what gap 13 counts. Also "A request
  that changes nothing is not broadcast", for the repeated `voice_state`.
- **Scenario:** the sharer sends `screen_start {audio:true}` ten times at
  once and then once every 10 s. Each restart costs every watcher 5 of its
  104–128 line weight. After about 21–25 restarts, roughly 2–3 minutes,
  every watcher's connection is killed with `renegotiate`. Their clients
  rejoin, and the rejoin forgets what they watched. They can watch again
  and the sharer repeats. Gap 13 puts the join churn at "about every
  twenty minutes". This route is about ten times faster. It reaches only
  people who chose to watch.
- **Verification:** a scratch engine unit test, not committed. A str0m
  client answered every offer. The watcher negotiated against a sharer
  whose screen alternated between published-with-audio and unpublished,
  which is what a restart does. The watcher's `lines` went 5, 10, 15, …,
  100 over 20 cycles: 5 per restart, never given back.
- **Known gap:** partly 13 ("every coming and going costs each other
  connection a track"). That text does not cover restarts, or their weight.
- **Suggested fix:** on a restart, keep the watchers' screen m-lines and
  carry the new capture on them. Reset only `pt`, `seq_base`, `seq_last`
  and `told` of those `TrackOut`s, and do not set them `ToStop`. The
  sharer's own recvonly slots can be reused in the same way. Failing that,
  charge a restart 5 tokens of `voice` (`take_n`). Separately, do not
  broadcast `voice_state` from `screen_share` when `p.screen` was already
  `true`.
- **Suggested test:** an engine unit test with a str0m client that answers.
  A watcher plus a sharer restarting N times; assert that the watcher's
  `lines` does not grow per restart, or that it stays alive. Also a
  protocol test: a second `screen_start` while sharing does not send the
  same `voice_state` again.

### R04-4 — The stream allowance can be spent by a forged source address

- **Severity:** low
- **Where:** `voice.rs:940-953`. The datagram is matched to a peer with
  `rtc.accepts`, which for non-STUN traffic compares only the source
  address (str0m 0.25 `lib.rs:1981-2002`). Then `takes_stream` (`voice.rs:
  1211-1228`) reads the SSRC from the cleartext RTP header and records it
  before SRTP authentication.
- **Rule broken:** "one member cannot degrade others beyond what Known
  gaps already admits". Gap 13 admits that a forger can point media at a
  victim, not that a forger can take away the victim's ability to send.
- **Scenario:** an attacker who can forge UDP source addresses sends
  datagrams that look like RTP, from the victim's address and port, with a
  new SSRC each time. Each one uses up one of the victim's 32 burst
  allowances, after that one refill every 2 s (`NEW_STREAMS_PER_SECOND`),
  and one of 2048 for the whole connection (`MAX_STREAMS`). SRTP then
  rejects the packets, but they were already counted. At more than 0.5
  forged SSRCs a second, the victim's real screen-share SSRCs are dropped
  (`takes_stream` returns `false`), so the share never shows. After about
  70 minutes the connection can never start a new stream.
- **Known gap:** no (related to 13).
- **Suggested fix:** count an SSRC only after str0m has authenticated a
  packet of it. For example, after `peer.input(input)`, record `ssrc` if
  `rtc.direct_api().stream_rx(&ssrc)` exists. If the concern is memory that
  str0m keeps before authentication, check in str0m whether such state is
  created for packets that fail SRTP. If it is not, this check can move
  behind decryption. Otherwise, only accept unknown SSRCs while a
  negotiation is open, which honest clients follow.
- **Suggested test:** an engine unit test. Feed a peer 40 RTP-shaped
  datagrams with random SSRCs from its own nominated address, then one
  real packet with a new SSRC, and assert that the real one is taken.

### R04-5 — `voice_sdp` has no budget of its own, and the code and comment disagree

- **Severity:** low
- **Where:** `ws.rs:1393-1405` ("No budget of its own"), `app.rs:1329-1334`
  (forwards whenever the session is in voice), `voice.rs:755-762` (the
  engine drops it if no offer is pending), against `budget.rs:87-89`
  ("`voice_signal`: Answers to the server's offers, and watching a screen
  or not").
- **Rule broken:** "Put whatever is stored, fans out or costs work on a
  budget". Also, the budget documentation says something the code does not
  do.
- **Scenario:** a member in voice sends 128 kB `voice_sdp` frames as fast
  as the `requests` budget allows (30 a second, so about 3.8 MB/s). Each
  frame is copied into the unbounded `mpsc` channel to the engine thread
  and only dropped there. Normally the engine keeps up. Under the
  conditions of gap 3 (the engine busy with a UDP flood), the queue grows,
  and it grows faster with several members.
- **Known gap:** no.
- **Suggested fix:** keep "offer outstanding" in `VoicePresence`. Set it
  in `on_voice_event` on `Event::Offer`, clear it in `voice_answer`. Drop
  an unasked answer in `ws.rs` without sending it. Or charge
  `voice_signal`, as `budget.rs` says. Either way, make the comment and the
  code agree.
- **Suggested test:** in `protocol.rs`, a member in voice with no offer
  outstanding sends 100 large `voice_sdp` frames. Expect no
  `voice_closed`, and the next `voice_join` or offer to work normally.
  Test the budget if one is added.

### R04-6 — An offer that is not SDP is announced as a join

- **Severity:** low
- **Where:** `ws.rs:1377-1391` checks only the length. `app.rs:1083-1162`
  inserts the presence, ends the member's previous connection ("moved"),
  and broadcasts the join before the engine has parsed anything. The
  engine then reports `negotiation_failed`, and a leave is broadcast.
  `protocol.rs:480-492` accepts this behaviour.
- **Rule broken:** "Do not pass on what would mislead or break an honest
  client." "Check every field on the server (type, length, range, form)
  before it is used".
- **Scenario:** a client sends `voice_join` with `sdp: "x"`. Everyone in
  the channel sees the member join and leave, a notification sound in
  most clients. The member's working voice connection on another device is
  dropped. The budget limits this to 10 at once, then one every 10 s.
- **Known gap:** no.
- **Suggested fix:** in `ws.rs`, parse with
  `str0m::change::SdpOffer::from_sdp_string` (cheap, at most 32 kB) and
  refuse with `bad_request` before `voice_join`. The engine still parses
  it again, which is harmless.
- **Suggested test:** change the assertion at `protocol.rs:480` to expect
  an `error` with `ref: voice_join`, and no `voice_state` for B.

### R04-7 — `resync` can skip `voice_reconcile`

- **Severity:** low
- **Where:** `ws.rs:552-568`. The `?` on `app.db.user`, `ready_for` and
  `dm_peer_names` returns before `app.voice_reconcile()` and
  `app.tables_reconcile()`.
- **Rule broken:** "Decide authority at every request from the database".
- **Scenario:** an admin takes `view` on a voice channel away from a
  group. While building the `ready` for any online user, a database read
  fails (busy, I/O). The ACL change is already committed, but
  `voice_reconcile` never runs. Members who can no longer see the channel
  stay in it, hearing and being heard, until the next resync. The voice
  engine itself does not ask the database again.
- **Known gap:** no.
- **Suggested fix:** run the reconcile in any case. Collect the first
  error and return it after `voice_reconcile` and `tables_reconcile`.
- **Suggested test:** hard to cause from outside. At least add the missing
  "lose `view` mid-call → `voice_closed: no_access`" test (section 3).

### R04-8 — Two engine steps outside per-connection containment

- **Severity:** info
- **Where:** `voice.rs:950-953` (`takes_stream` is called directly) and
  `voice.rs:1036-1041` (`self.peers[idx].takes(mid, &codecs)` calls
  str0m's `match_params` and `media(mid)` outside `contain`).
- **Rule:** "A failure ends the request, never the process". It is
  upheld by `guarded`, but at the cost of every voice session.
  ARCHITECTURE promises that a participant's bad input costs "that
  participant ... and nobody else notices".
- **Scenario:** no panic was found in either today. `takes_stream` is
  saturating float arithmetic. The risk is a future str0m change in
  `match_params`.
- **Known gap:** no.
- **Suggested fix:** wrap both in `contain`.
- **Suggested test:** none needed beyond the existing
  `what_breaks_one_connection_costs_that_connection`.

### R04-9 — `voice_mute` leaks a little

- **Severity:** info
- **Where:** `ws.rs:2042-2050`.
- **Rule:** "refuse what someone may not see like what is not there".
- **Scenario:** a moderator who cannot see a private voice channel
  sends `voice_mute on:true` for a member. "Nothing to change" means
  another moderator already muted that member, which `voice_state` tells
  only those who see the member's channel. The mute applies server-wide,
  so this is consistent with its design, and the leak is a single bit.
- **Known gap:** no.
- **Suggested fix:** accept it, and document it; or make a repeated mute
  confirm instead of refuse.

## 3. Missing tests

None of these is found in `server/tests/protocol.rs` or `rtc.rs`.
Checked with grep for the codes and reasons.

1. **Losing `view` mid-call:** no test expects `voice_closed` with
   `no_access` (`app.rs:1052`).
2. **Timed out mid-call:** `voice_closed` with `timed_out`
   (`ws.rs:1956`) is never asserted.
3. **Removed or banned mid-call:** `remove` → `voice_kick(code)`
   (`ws.rs:1835`) is not asserted for voice.
4. **Losing `share` while sharing:** the share ends through
   `voice_reconcile` (`app.rs:1047-1049`). Also, `screen_start` refused by
   the `share` list: no test sets an ACL on `"perm": "share"`. The existing
   test covers only the silenced paths.
5. **Size limits:** an offer over 32 kB and an answer over 128 kB are
   refused (`ws.rs:1381`, `1400`).
6. **A mute survives leave and join** (`hub.gagged` read in
   `voice_join`), and a restart (R04-1).
7. **`screen_watch` across channels, or on someone not sharing:** asserted
   only indirectly.
8. **`rtc.rs` has only honest flows** (two tests). No end-to-end test with
   hostile media checks any of these:
   - packets above the voice rate are not passed on;
   - many SSRCs stop at the stream allowance;
   - a gagged peer's RTP does not reach others;
   - a deafened peer gets video but no audio;
   - media does not cross channels.

   Most of these are argued in unit tests, but not on the wire.
9. The engine tests do not cover R04-2, R04-3 and R04-4.

## 4. Checked and upheld

- **Fields:** `voice_join` checks the channel (exists, kind voice, `view`)
  through `self.channel(.., ChannelKind::Voice, Perm::View)`, the offer
  length (32 kB), the room size (`MAX_VOICE_MEMBERS` = 50, checked during
  the turn) and `active` (timeout). `voice_sdp` has a 128 kB cap.
  `screen_watch` resolves `user` only as a lookup key in the voice map, and
  the frame cap bounds it.
- **Authority per request:**
  - `screen_start` asks the database for `share` and `speak` and checks
    `voice_silenced` each time.
  - `voice_reconcile` re-reads every participant from the database after
    every resync. It kicks on lost `view` (also when the member no longer
    exists or the read fails), stops a share on lost `share`, and re-gags
    on lost `speak`.
  - Timeout, kick, ban and channel deletion each end voice.
  - `voice_kick` checks that the moderator sees the channel and the rank
    (`member_below`).
- **Server-side silence:** `gagged` and `listen_only` are combined into
  `SetGagged` (`app.rs:1150-1155`, `1066-1074`, `1176-1182`), and the
  engine drops all RTP of a gagged sender (`voice.rs:1006`), screens
  included. A share also ends when its owner is silenced (tested). Deafen
  stops audio and keeps video (`voice.rs:1022`).
- **Forwarding scope:** media goes only to peers in the sender's channel,
  whatever tracks they still hold (`voice.rs:1018`), only on tracks for
  the sender's current epoch, and only to connected receivers
  (`voice.rs:1615`). Screens go only to watchers whom both the hub
  (same channel, sharer sharing) and the engine (`screen.want`, not self)
  accept. A stopped share drops its watchers in both places.
- **Bounds:**
  - per-track upstream token buckets, with 64 bytes of overhead per packet;
  - `MAX_LINES` per connection, staggered per session;
  - an allowance and a total for new streams;
  - `CONNECT_WITHIN` and `ANSWER_WITHIN`;
  - keyframe requests rationed per viewer, plus a throttle on the sharer
    side;
  - a `ScreenCodecs` event at most once per track (`told`);
  - one connection per person and per session.
- **No panics on input:**
  - `rtp_ssrc` checks the length before indexing;
  - `candidates[0]` is non-empty by `ensure!`;
  - the sequence numbering uses `checked_sub`, `checked_add` and
    `saturating_add`;
  - stats use `saturating_sub` and filtered divisors;
  - every per-peer step runs in `contain`, and the engine in `guarded`;
  - joins run in `catch_unwind` before anyone else is affected;
  - the SDP fuzz unit test exists.
- **Cleanup:**
  - a closing connection always sends `Leave` to the engine, even if the
    hub had no presence (`app.rs:648-650`);
  - `forget` drops `ToOpen` tracks and watchers;
  - events carry a `tag`, so reports about a stay that ended do not reach
    the next one;
  - stats are removed;
  - an engine reset closes everyone with `server_error`.
- **Changes that change nothing:** `voice_state` repeated, `screen_stop`
  when not sharing, an answer to no offer, a watch that changes nothing,
  and a `voice_mute` to the current state are all silent or refused.
- **Reflection:** unauthenticated UDP is never answered (`accepts` before
  `input`; test `the_voice_port_answers_no_stranger`).
- **`media.rs`:** all indexing goes through `get` with `?`, the JPEG walk
  always moves forward (`len.max(2)`) and ends at the end of the data, and
  there is no arithmetic on input that could overflow (`at + n` on a
  `usize` bounded by the data length).

## 5. Open questions

1. R04-3: should restarts reuse the watchers' lines (preferred), or only
   be charged more? A codec switch after `screen_codecs` is an honest
   restart and would benefit from reuse too.
2. R04-2: should a self-mute be enforced in the engine? It costs nothing
   and removes a way to mislead, but a client that is "muted" yet sends
   audio may be how push-to-talk with a hidden indicator is meant to work.
   Nothing in ARCHITECTURE says so.
3. R04-4 depends on whether str0m 0.25 allocates per-SSRC state for
   packets that fail SRTP authentication. If it does not, the counting can
   simply move behind decryption.
4. Listen-only participants still offer a microphone line. Every other
   peer gets a downstream track for it (`Published.voice =
   mid_in.is_some()`), which costs lines and carries nothing. Should
   `voice` be false for silenced peers? It is minor, and would need a
   renegotiation when a member is silenced or unsilenced.
