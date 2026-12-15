# Review, round 2 (2026-12-15): findings as they came in

One table per reviewer, condensed from its report. `run` = reproduced or
measured, `read` = from the code alone.

## 28 Docs against code

| id | sev | how | finding | fix |
|---|---|---|---|---|
| R2-28-1 | Med | run | `SECURITY.md:10-12` sends reporters to GitHub's private vulnerability reporting, which is off on the public repository: no private channel exists | Enable it in the repository's security settings, or name a contact |
| R2-28-2 | Med | read | `ARCHITECTURE.md:763` and `testing.md:79-80,87` say the release does not run `check.mjs --packaged`; `release.yml:46` does, and gap 31 says so | Delete the stale sentences |
| R2-28-3 | Med | run | `testing.md` counts drifted: hostile-server 24→26, desktop check 24→25 (`trim` missing), `rtc.rs` 6→7, server unit tests 126→127 | Update; see idea below |
| R2-28-4 | Med | read | `native/RELEASE.md:129,178`: `interop.sh` "20 checks", it makes 24 | 24 |
| R2-28-5 | Med | read | `native/RELEASE.md:22`, `LOOK.md:88`: "eight" themes, there are nine | nine |
| R2-28-6 | Low | read | `LOOK.md:32-34` says terms get a dotted line; `rich.rs:323` draws a solid one | Move to the differences |
| R2-28-7 | Low | run | Gap 31 says `msrv`, `native-lock`, `docker`, `audit.yml` had not run; all have run and passed | Drop the sentence |
| R2-28-8 | Low | read | CHANGELOG stops at 0.1.13; five shipped changes since are unlisted; 0.1.8's "an ability of their own" was replaced | An "Unreleased" section |
| R2-28-9 | Low | read | `native/RELEASE.md`: tag `native-v0.1.0-rc.2` (:236), `tests/loopback.rs` path (:216), "after 0.1.0" (:156) stale | Correct |
| R2-28-10 | Low | read | Components diagram: `auth.rs` described as holding the signed strings (they are in `proto/`); `lib.rs` line cut off; `main.rs` missing | Reword |
| R2-28-11 | Low | read | `desktop/memory.mjs` not in `testing.md`; `docs/readme/social.png` referenced nowhere; schrottdrift README "about 94 kB" is now 100 644 B | One line each |
| R2-28-12 | Low | read | Since 33c71eb the native window is see-through only where `icon::see_through()` holds; `ARCHITECTURE.md:1143-1153`, `LOOK.md:103-106` do not say so | Say so |

Ideas: a `docs.check.mjs` that holds each count in the docs against one made
from the source (or drop exact counts from prose); one place for "which
workflow runs which check"; a docs line in CONTRIBUTING.

Seen in passing: `audit` failed on main on 2026-12-14 (both cargo jobs); the
comment on migration 16 may not hold if `regular` shipped before v15.

## 34 Privacy and the life of data

| id | sev | how | finding | fix |
|---|---|---|---|---|
| R2-34-1 | Med | run | Deleted and edited-away text stays readable in `schatter.db`: no `secure_delete` (`db.rs:529-531`). A deleted channel left 2928 of 3000 messages in free pages; with the pragma on, 0, at no measurable cost | `conn.pragma_update(None, "secure_delete", "ON")` in `init`; `wal_checkpoint(TRUNCATE)` after purges; a test that greps the file |
| R2-34-2 | Med | run | "Photos lose their location data" holds only for JPEG and PNG (`client/src/lib/files.ts:107`, `native/src/fetch.rs:491`); WebP and HEIC/AVIF go up with GPS | Strip RIFF `EXIF`/`XMP ` from WebP; drop the Exif item or warn for HEIC/AVIF/TIFF; README names the formats |
| R2-34-3 | Low | read | The web client's `schatter.inbox` and `schatter.mine` keep text that was purged, edited away, or deleted while offline (`server.svelte.ts:1321`, `:2043`, `inbox.svelte.ts`) | Clear on `purged`, update on `edited`, reconcile against history |
| R2-34-4 | Low | read | `.pre-vN` database copies (`db.rs:2590-2628`) are kept forever and hold everything since deleted; README silent | Document, log at start, or expire |
| R2-34-5 | Low | read | `presence_get` (`app.rs:572-601`, `ws.rs:1021`) gives any member exact `online_since`, device count, voice RTT, loss and byte rates of anyone | Round, restrict to self and moderators, or document |
| R2-34-6 | Low | read | Native `store.rs:535` keeps a removed server's address, name and key in `server.json` | "Forget this server", or document |
| R2-34-7 | Info | read | Nothing says what is kept after someone leaves; no way to erase a person | A "What a server keeps" section; `--forget-member` |
| R2-34-8 | Info | read | A file a moderator deleted is still named with size and hash in the message's signed `meta` | Note in gap 14 |

Seen in passing: `presence_get` answers about a member who has blocked the asker (area 08).

## 16 Security architecture: identity and keys

| id | sev | how | finding | fix |
|---|---|---|---|---|
| R2-16-1 | Med | run | "Trust the new key" shows neither key and pins whatever key answers the next connection, not the one refused (web `server.svelte.ts:930-935`, `:1757-1762`; native `net.rs:1615-1623`). A third key was pinned silently in a scratch check | Keep the refused id with the error, show old and new fingerprints, and *set* the pin to that id |
| R2-16-2 | Med | read | Importing an identity overwrites the key in use with no question and no copy (web `app.svelte.ts:1064-1082`, native `ui/settings.rs:241-273`); the key is the account and its ownerships | Keep the old identity aside, ask when the key differs |
| R2-16-3 | Med | read | Names and pictures are the server's word and no client remembers which key bore which name: a hostile server can list its own key as "Alice" and its messages show as signed. Not under Known gaps | List it; a client-side key→names record, a mark on a name that changed key |
| R2-16-4 | Low | read | `--reset-owner` (`db.rs:2296-2299`) leaves the old owner an admin: fine for a lost key, not for a stolen one | Document, or `--demote` |
| R2-16-5 | Low | run | The web import (`identity.ts:88-105`) takes files the core refuses: `v` missing, `v: 2`, upper-case secret. A future hybrid `v: 2` file would be read as v1 | `if (data.v !== 1) throw`; same vectors in both tests |
| R2-16-6 | Low | read | Two tabs, or two native instances, write one identity over the other; native Export reads from disk and can create and export a key that is not in use (`ui/settings.rs:214`) | A `storage` listener; export the in-memory identity; a lock file |
| R2-16-7 | Low | read | No test reaches `identity_changed`, `trustNewIdentity` or `Retry { trust: true }` in either client | Add them |
| R2-16-8 | Info | read | Docs overstate: the Encryption table for people using the operator's own page; Scatter layer 1 needs gap 17 closed and servers keyed by id, not address; "hybrid without breaking identities" ignores that the user id is an Ed25519 key everywhere; nothing documents key lifetime, loss, theft, rotation | Reword; write a keys document |
| R2-16-9 | Perf | run | Web verify costs about 1.7 ms per signature; 0.78 ms of it is the torsion check on R. 1000 checks in a frame freeze the page 1.7 s | Cofactorless check (`R' = [s]B − [k]A`, compare bytes): about −45 % |

Ideas: device keys signed by the identity key (non-extractable browser keys,
revoking one device, one MLS leaf each); a signed succession from an old key
to a new one, with a recovery key for loss; a passphrase on the export; a
reminder to back up on claiming a server or receiving a role; key the server
list by key, not address; a signed profile.

## 02 Server: message requests

| id | sev | how | finding | fix |
|---|---|---|---|---|
| R2-02-1 | Low | run | A `read` with a `seq` past the newest message moves nothing, yet every device of the member is told: `ws.rs:1491` drops `set_read`'s `changed` flag | Broadcast only if `changed`; add `i64::MAX` to the fix-02 test (`protocol.rs:10614`) |
| R2-02-2 | Low | run | An empty conversation opened before the peer chose `dm_policy: nobody` still carries a first message, pokes and `eph` to them (`ws.rs:1906-1914`, `:3131`); up to 100 can be kept "armed" | Treat a conversation with no message as new in `send`, `eph`, poke |
| R2-02-3 | Info | run | Sending again under the id of a deleted message is charged to the day's text before it is refused (`ws.rs:3183-3188`; `message_ref` skips tombstones) | Check the id with tombstones included |
| R2-02-4 | Low (perf) | run | Empty conversations opened *toward* one member have no end; `dms()` (`db.rs:1318-1322`) costs 1 ms at 1000, 22.6 ms at 20 000, twice per `ready` | Drop empty ones in SQL; bound those a member is part of |
| R2-02-5 | Info (perf) | read | `eph` runs one `blocks` query per online viewer, `here` one `user` + `allowed` per online user, inside the turn (`ws.rs:3322-3325`, `:3160-3166`) | One query for the blocker set |
| R2-02-6 | Info | read | A conversation whose messages were all deleted leaves `ready` but is never let go as empty (`db.rs:1321` vs `open_dm`'s eviction) | One notion of "empty" |

Ideas: one helper `Db::dm_started(channel)` for all five places;
`#[must_use]` on the "changed" result of `set_*`.

## 01 Server: handshake, login, invites, bans

| id | sev | how | finding | fix |
|---|---|---|---|---|
| R2-01-1 | Med | run | Every key that signs correctly but is refused (no invite) leaves a `Budgets` entry in `App.budgets` for up to an hour: `ws.rs:517` calls `app.budgets(user)` before the invite check, against what fix-01 (R01-4) says. Measured +1573 B per refused login at 6460/s; 64 addresses at the default connect rate hold about 720 MB | Read `known_budgets`; create the entry only after admission. Test `a_refused_stranger_leaves_nothing_behind` |
| R2-01-2 | Low | run | `--domain` on a port other than 443 derives `public_url` with the port (`lib.rs:219-221`), so browsers behind a 443→8443 forward are all refused `bad_signature` | Accept the bare name too, or warn at start; README |
| R2-01-3 | Low | read | Five handshake tests report 01 §3 asked for are still missing: bad nonce, `auth` before `hello`, bad host, silence until `LOGIN_TIMEOUT`, a banned key with a valid invite | Add them |
| R2-01-4 | Info | read | The 300 kB `hello` case of `a_connection_that_has_not_logged_in_may_send_little` (`protocol.rs:9938-9942`) passes without the fix | Use a valid nonce plus padding |
| R2-01-5 | Info | read | The self-signed certificate is made once (`tls.rs:60-64`); a later `--domain` or voice IP is not in it and nothing says so | Warn or regenerate |

Ideas: refuse blocked addresses before the upgrade; rejection sampling in
`random_code`; sweep idle budgets every 5 minutes instead of hourly.

Seen in passing: `LOGIN_TIMEOUT` does not cover the wait for `app.turn()`
(area 11); `active_ban` runs a `DELETE` on every stranger's login (area 04).

## 17 Native: networking, storage, fetching

| id | sev | how | finding | fix |
|---|---|---|---|---|
| R2-17-1 | Med | run | Every queued upload holds its whole file in memory (`net.rs:2282-2318`, `fetch.rs:372-411`); only sending is limited to 2, and the size cap is the server's unbounded `limits.upload`. 12 queued 200 MB files: RSS 26 MB → 2429 MB | Prepare lazily in `begin_part`; clamp to a client constant (2 GiB). Better: streamed uploads |
| R2-17-2 | Low | read | Ephemeral attachments are read with `std::fs::read` after a size check, awaited on the network task (`net.rs:2527-2546`): a FIFO stalls every server, `/dev/zero` allocates without end | `store::read_up_to` in both places |
| R2-17-3 | Low | read | No single-instance guard: two processes rewrite `server.json` (a pin can be lost) and may both generate an identity on first start | A file lock in `Store::at`, hand-off to the running instance |
| R2-17-4 | Low | read | `Cmd::Connect` to an online server (invite or claim) and `Cmd::Remove` skip `lost()`: ephemeral transfers keep their share of the 64 MB and 32 slots; after `Remove`, until restart | One `forget_connection(server)` for all three paths |
| R2-17-5 | Low | read | Location stripping fails open: a JPEG with fill bytes, any WebP or MP4 is sent as is, and the person is not told (`fetch.rs:496-502`; same in the web client, see R2-34-2) | Skip fill bytes, strip WebP chunks, say when stripping failed |
| R2-17-6 | Info | read | The 600 s download limit is for the whole body (`net.rs:2759`): 2 GB needs 3.6 MB/s, and a failure starts from 0 | Idle timeout plus floor rate when streaming lands |
| R2-17-7 | Info | read | `save_beside` overwrites an existing `<to>.part`; `SaveBytes` writes in place; crashed `*.tmp` files are never cleaned | Small fixes |

Seen in passing: thumbnails made by `prepare` ignore EXIF orientation (`fetch.rs:416`).

## 36 Product: what is missing

| id | sev | how | finding | fix |
|---|---|---|---|---|
| R2-36-1 | Med | run | Opening Moderation → Audit log sends `audit_get` 20 times in under 400 ms: the `$effect` in `Moderation.svelte:21-25` subscribes to what `loadAudit` changes. The read budget drains and "Slow down a little." stays under the composer | `else untrack(() => conn.loadAudit())` (tested: 1 request, 0 errors); assert one `audit_get` in `e2e/smoke.mjs` |
| R2-36-2 | Med | run | A member on a new device gets no way to bring their identity: `Welcome.svelte` only makes a new key, then the server says "invite-only"; import is hidden in Settings → Profile | "I already have an identity" on the welcome and invite-only screens |
| R2-36-3 | Low | read | The invite landing page does not name the server being joined, though `/api/info` serves name and picture without login | Show them |
| R2-36-4 | Low | read | The member list (`Members.svelte:31-34`) has no filter; at 1000 members a moderator scrolls | Reuse NewDm's filter |
| R2-36-5 | Info | run | `e2e/smoke.mjs:1609` failed once under CPU load, passed 111/111 alone | More margin |

Ideas, in the reviewer's order of what blocks everyday use:

1. **Notifications while no page is open, and an installable web app.** No
   manifest, no service worker; on a phone nobody is ever notified. Web Push,
   opt-in, with contentless payloads. Decide Decision 1 again now.
2. **Search with FTS5.** Measured at 1 M messages: file +64 % (108 → 177 MB),
   a one-word query limited to 3 channels 2.5 ms, 1000 inserts 2.9 ms. Must
   filter by visible channels inside the query and quote client terms.
3. **A report flow** for channel messages only, to moderators who can view
   that channel: one table, two frames, one tab.
4. **Owner tools:** `schatter --backup DIR` (`VACUUM INTO` plus `files/`);
   a notice or badge when guests join; a server description shown on the
   invite page.
5. **Moderator tools:** purge on kick and timeout, slow mode per channel,
   pinned messages; a typing indicator last.
6. `everyday-completeness.md` §14 should say what was built since and what
   comes next; the Roadmap has nothing for phones before "mobile apps".

## 32 Changes since round 1, and do its fixes hold

| id | sev | how | finding | fix |
|---|---|---|---|---|
| R2-32-1 | Low | run | Person card: the pointer's `.arrow` rule from #6 (`PersonCard.svelte:481`, `:711`) also styles the ↑/↓ glyphs of the connection details from #5 (`:499-510`, `:890`): they become 11 px absolutely placed, clipped triangles and the rows lose their up/down sign | Rename one class or select `.way .arrow` |
| R2-32-2 | Info | run | `docs/review/fixes/` cites 8 test names that no longer exist (renamed, or main's test kept); `protocol.rs:10525`'s comment and `net.rs:4829`'s name say the opposite of what they assert | A line per name; rename the two |
| R2-32-3 | Info | read | Voice #2: `out.stamp` records the timestamp as sent before the stream lookup that can fail (`voice.rs:1923`); harmless as written | Look the stream up first |

Round 1's fixes hold: every check in `CLAUDE.md` passes (protocol 173, server
lib 127, 0 failed, 0 ignored), no `#[ignore = "open: R…"]` test is left, and
the fixes most at risk in the merge with main were each confirmed by name.

Ideas: a CI check that every test name cited in `fixes/` exists; a style lint
for one class with two rule blocks in one `.svelte` file; one shared
`CARGO_TARGET_DIR` for the fuzz and attack crates in CI; the source link in
the native About.

Seen in passing: `icon::see_through()` opens an X11 connection synchronously
before the window exists (area 20); `desktop/memory.mjs` has no check in CI.

## 07 Server: HTTP, files, uploads

| id | sev | how | finding | fix |
|---|---|---|---|---|
| R2-07-1 | Med | run | One download costs O(attachments of that hash): `web.rs` `download` → `db.attachments_of_blob` (`db.rs:674`) returns every `files` row, then `allowed` runs 2 queries per row. 1 row 0.54 ms, 10 000 rows 42 ms, 50 000 rows 200 ms; at 10 000 another member's p90 went from 0.64 ms to 751 ms | `GROUP BY channel_id` (or dedupe in Rust), stop at the first allowed channel |
| R2-07-2 | Low-Med | run | `/api/upload/*` is exempt from the per-address limiter (`web.rs` `counted`); an unknown ticket is answered 36 000/s with no 429, each answer walking every ticket under the tickets mutex. R06-2's fix was lost in merge `9cc210b`, and `fixes/01-server-access.md` describes a limiter that is gone | Count the unknown-ticket arm; drop `expire` from that path |
| R2-07-3 | Low | run | A ticket takes empty or 1-byte pieces without end and without a budget (`files.rs` `Tickets::put`): 12 800/s, each a blocking task and an `open(O_APPEND)` | A floor for non-final pieces, or a piece count per ticket |
| R2-07-4 | Low | read | `limits::Arrivals` has no size cap; the 100 000 the fix doc describes went with the merge | A cap, refusing new addresses past it |
| R2-07-5 | Info | read | `/desktop/` has no bytes budget; `/f/` has one | Accept and write down, or add one |
| R2-07-6 | Info | read/run | Still no test for the 408 of a slow piece, the 10 s header timeout, the 431, or losing `Attach` mid-upload (all hold by hand) | Add them |

Performance: the web bundle is sent uncompressed. First load 1.12 MB; with
gzip 0.43 MB (−62 %; `index-*.js` 694 → 217 kB). `static_file` copies the
embedded bytes on every request (`into_owned`); `Bytes::from_static` avoids it.

Ideas: precompressed assets (about 30 lines); one grouped query for download
access; a per-ticket piece count.

Seen in passing: `--max-connects-per-minute 0` also switches off the HTTP
budget per address, and its warning does not say so (`config.rs:413`, `:309`).

## 15 Signed strings and cryptography

| id | sev | how | finding | fix |
|---|---|---|---|---|
| R2-15-1 | Med | run | No Rust test pins `verify_strict` (`proto/src/lib.rs:174`): replace it with `verify` and all 408 tests of proto, core and server still pass, while the identity key `0100…00` then signs any message | A `#[test]` in `proto` from four vectors: identity key, `R + T8`, `S + L`, a mixed-order key |
| R2-15-2 | Low | run / read | Two DM ids that collide (96 bits, about 2^48 work a side) merge into one channel of four members: `open_dm` (`db.rs:1298-1308`) adds members to a channel that already has others. Round 1's open question 1; no fix, no Known gap | Refuse in `open_dm` when `dm_members` holds anyone but the two |
| R2-15-3 | Info | run | Over 768 crafted vectors the web client and `proto::verify` disagree only on mixed-order keys (gap 30): web refuses 280, Rust accepts 280 | Refuse a key with a torsion part at login (one line), or R2-15-7 |
| R2-15-4 | Info | read | Web `verifyAudit` (`server.svelte.ts:3264-3276`) and core `verify::audit` (`verify.rs:170-178`) judge a moderator's deletion by different rules (`ts` equality; a broken entry) | Align the web to the core |
| R2-15-5 | Info | read | R11-10 still open: `random_code` (`auth.rs:26-33`) keeps its modulo bias and the comment says 60 bits (59.4) | Fix the comment or reject bytes ≥ 248 |
| R2-15-6 | Perf | run | Per signature: Rust 45.6 µs, noble alone 967 µs, web `verifyBytes` 1587 µs; 620 µs of that is `R.isTorsionFree()` on every signature (`verify.ts:35`) | See R2-15-7 |
| R2-15-7 | Idea | run | A cofactorless check in the web client (about 15 lines over noble's `Point`) agrees with `proto::verify` on 768/768 vectors, closes gap 30 on the web side and is 33 % faster (1073 µs). Same proposal as R2-16-9 | Needs the shared vectors |
| R2-15-8 | Idea | read | One `proto/vectors.json` for signed strings and verify verdicts, read by a `proto` test, `verify.check.mjs` and `native/crates/game` | About 50 lines |

Seen in passing: the server's secret key is in the database's `meta` table, so
every database backup is a copy of the server's identity (areas 16, 33).

## 12 Core: session, wire, verification, TLS

| id | sev | how | finding | fix |
|---|---|---|---|---|
| R2-12-1 | Med | run | A member's 4096 ephemeral messages with `ttl` 86400 fill the session's `Seen` (`session.rs:648-668`, `MAX_SEEN` at `:631`); it then refuses instead of evicting, so every ephemeral message from anyone is dropped as "a second time" for up to a day. One account needs about 34 minutes at the server's `messages` rate | Use `ephemeral::Seen` (evicts the soonest to end) with a cap per author |
| R2-12-2 | Low | run | The queue bound counts wire bytes: 31 MB waiting (not the documented 16) holds about 300 MB of heap, 520 MB at peak, through uncapped lists (`DmSettings.blocked`, `Acl.lists`, `ScreenCodecs.accepts`, `Messages.gone`, …) | Cap these lists in `check`, or `MAX_QUEUED` 4 MB; correct the doc |
| R2-12-3 | Low | run | A `challenge` after the login that names another server is passed on (`session.rs:1050-1241` has no arm for it) | `Unreadable`, or `Forged` when the id differs |
| R2-12-4 | Low | read | A `message_delete` audit entry is `Some(true)` though its `author` is unsigned; native shows "Mo deleted a message by Carol" as signed (`verify.rs:156-188`, `dialogs.rs:3120`); the web does the same | Document; show the author as the server's word |
| R2-12-5 | Low | run | `Timeouts { idle: Duration::MAX }` panics the session task at `session.rs:935` (`heard + t.idle`) | Clamp or `checked_add` |

Performance: `Frame::parse` of a 20 000-member `ready` (4.3 MB) takes 24 ms
against 13 ms deserialised straight into `Ready`: the internally tagged enum
buffers the whole frame first (1.85× CPU, about 10× transient memory).
`verify::message` costs 61 µs. `cargo test -p schatter-core` takes 65 s.

Ideas: one `Seen` for both places; read the tag first, then the variant;
build the TLS `ClientConfig` once so reconnects can resume; charge the queue
by estimated heap.

## 06 Server: budgets, limits, config

| id | sev | how | finding | fix |
|---|---|---|---|---|
| R2-06-1 | Med | run | `storage_of` (`db.rs:553-563`) scans `files` on every `file_begin` (`ws.rs:1812-1817`), inside the turn and before the 4-ticket check: 203 ms at 100k files, 2.9 s at 1M (no index on `uploader`; the plan walks `files_hash`). Same as R2-04-4 | `INDEX files(uploader, hash)`, `uploads(user)` (0.33 ms / 6.6 ms); refuse a member with four tickets before either query |
| R2-06-2 | Med | run | Same as R2-01-1: a refused stranger leaves a `Budgets` entry (+1473 B, 6200/s). Also: from the 21st try a stranger with no invite is told `rate_limited`, not `invite_required` | As R2-01-1; test 25 tries with one key |
| R2-06-3 | Low | read | Same as R2-07-2: `/api/upload/*` is uncounted and an unknown ticket runs `tickets.expire` (`web.rs:118-120`, `:534-542`), since commit `73a7a1e` | As R2-07-2 |
| R2-06-4 | Low | run | Same as R2-07-4, measured: 1 M /64s take 100 MB in `Arrivals` (`limits.rs:68-111`) and the sweep holds the lock 30 ms | Cap at 100 000; `retain` |
| R2-06-5 | Low | run | Since R05-8, a clock stepped forward turns the daily text and upload counters into one total until that future date (`db.rs:571-581`, `:1903-1911`) | Keep the protection only for a step of a day |
| R2-06-6 | Info | read | `fixes/01-server-access.md:114-133` (R05-1) does not match the code (1024 + 128/s vs 1200/min, the cap, what is counted); the warning for `--max-connects-per-minute 0` (`config.rs:323-329`) omits HTTP | Correct both |
| R2-06-7 | Info | read | `0` for `--max-upload-mb`, `--storage-quota-gb` or `--upload-daily-mb` turns uploads off with a misleading answer; `--screen-max-mbit 0` and `--max-connections 0` are raised silently | Warn or refuse in `checked()` |

Ideas: running counters for storage instead of sums; a smaller `Budgets`
(about 200 B instead of 1.4 kB, one lock); a written rule that checks reading
nothing come before checks reading the database, and the budget before both
(`file_begin` and `DmOpen` break it).

## 04 Server: database

Measured on a 1.27 GB database built through the real `Db::open`: 10 000
members, 500 channels, 2 M messages, 200 000 files, 500 000 audit entries.

| id | sev | how | finding | fix |
|---|---|---|---|---|
| R2-04-1 | **High** | run | Round 1's `messages_live` index (migration 16) made the planner walk every unread live message for the `mention_all` count in `CHANNEL_COLUMNS` (`db.rs:2803`). `channels(user)` — every `ready`, every `resync` for every online member, every moderator `audit_get` — takes 1.8–2.3 s; 209 ms at schema 15; 4.4 ms with `INDEXED BY messages_mention_all`; 3.9 ms after `ANALYZE` | `INDEXED BY messages_mention_all` in that subquery; a plan test on the subquery and a step bound |
| R2-04-2 | Med | run | `files_of` (`db.rs:631`) sorts every file of the channel: 184–243 ms at 100k files, 8 a second per member under `reads` | `INDEX files(channel_id)`: 2.3 ms |
| R2-04-3 | Med | run | `unused_blobs` (`db.rs:2054`) scans all of `blobs` on each delete or edit of a message with a file, each file delete and purge batch: 62 ms at 200k blobs | Check only the hashes just dropped; full sweep hourly |
| R2-04-4 | Low | run | Each upload ticket pays `storage_used` (10–16 ms) and `storage_of` (28 ms); an admin's `ready` pays `storage_used` | Indexes; a running total |
| R2-04-5 | Low | run | `delete_channel` (`db.rs:2526`) is one transaction: 6.3 s of the turn for a 500k-message channel | Hide at once, delete in batches |
| R2-04-6 | Low | run | Missing indexes: `invites(created_by)` (`invite_create` 11 ms, `invites` 110 ms), `read_state(channel)` (29 ms per dropped DM), `notify_prefs(scope)`, `channel_acl(subject)` (leave 24 ms); `drop_unused_files` scans `users` twice | One migration 17 |
| R2-04-7 | Low | read | `--reset-owner` opens a second connection with no `busy_timeout`, and a newer binary run that way migrates the database under the running older server (`lib.rs:90`) | `busy_timeout`; refuse to migrate there |
| R2-04-8 | Info | run | Nothing pins the planner's choice: no `ANALYZE` / `PRAGMA optimize`, and fix-05's plan test passes with the regression | See ideas |

Other timings: `users()` 31 ms per `ready`; history pages 0.4 ms; `purge_more`
74 ms per 1000; migration 15 → 16 took 7.0 s and needs as much free disk again.

Ideas: `PRAGMA optimize` at open and hourly; a plan test over every statement
that fails on `SCAN` of a table members can grow; `last_seq` per channel so
`ready` stops computing counts; a read connection outside the turn; keep the
seeding harness as an `#[ignore]` test.

## 24 Web client: voice

| id | sev | how | finding | fix |
|---|---|---|---|---|
| R2-24-1 | Med | run | The soundboard cache is keyed `server:<file>` with no server in the key, and the bytes are never checked against the hash (`Soundboard.svelte:58`, `:65-69`; `voice.svelte.ts:309,820`). One server can choose what another server's button plays into that server's call; reproduced with 0 requests to the honest server | Key by server; check fetched bytes against the hash |
| R2-24-2 | Med | run | A mic test stopped while the microphone is still being fetched (permission prompt open) starts anyway with the dialog closed: `stopTest()` only acts once `testing` is set (`voice.svelte.ts:769-797`). The mic stays live with nothing on screen | A `testPending` flag; a step in `voice-local.mjs` |
| R2-24-3 | Low | read | A server sound is fetched with `response.arrayBuffer()` and no size limit; everything else uses `bodyUpTo` | `bodyUpTo(response, conn.pictureLimits[0])` |
| R2-24-4 | Low | run | `e2e/voice-local.mjs`, `hostile.mjs` and `render.mjs` are not run in CI (`ci.yml:123-124` runs only `smoke` and `older`); `voice-local` takes 8.1 s | Add them to the `e2e` job |
| R2-24-5 | Info | read | `mayHold` (`voice.svelte.ts:1356`) accepts our own id: a server can name a stream after us, and its meter fights the local one | `user !== me` |
| R2-24-6 | Info | run | RNNoise costs 1.54 % of a core per call and runs while muted, deafened or not pressing push-to-talk | Skip the detector while the gate is closed |

## 05 Server: voice and screen sharing

| id | sev | how | finding | fix |
|---|---|---|---|---|
| R2-05-1 | Low | run | Unwatching and watching again gets around the keyframe ration: each new track has a fresh `Asks` (`voice.rs:1406`) and `Cmd::Answer` asks the sharer directly (`:968-973`). 12 forced keyframes in 8 s where the ration allows 3; every viewer pays | Keep the ration per (viewer, origin) on the `Peer`; send the watch-start request through it |
| R2-05-2 | Low | run | A share started again after a codec change asks the sharer for no keyframe (`voice.rs:957-967`), and one sent before the engine reads the answer is dropped (`:1637-1639`): viewers wait for their own PLI | A `keyframe_due` flag, asked on the first packet of the new capture |
| R2-05-3 | Low | run | Each `voice_join` costs about 1 ms on the single voice thread (954 µs building the `Rtc`, `voice.rs:1049-1058`): 100 accounts sending their 10 joins hold every call about 1 s | Build the `Rtc` and answer in `spawn_blocking` in the handler |
| R2-05-4 | Info | run | An offer that parses but names too many streams is still announced as a join then a leave, and ends the member's other voice connection (`ws.rs:1575` checks only `is_offer`) | `is_offer` also requires `modest(offer)` |
| R2-05-5 | Info | run | Engine fixed costs at 500 peers: 53 µs per wake-up, 555 µs per `negotiate` pass (O(N²) across the server); one join in a channel of 50 is 49 passes, about 27 ms | Negotiate per channel; timers by deadline |

Seen in passing: one hostile viewer claiming only H.264 moves an honest share
to H.264 (`onScreenCodecs` takes the intersection; area 24).

## 23 Web client: rendering, markup, XSS, CSP

| id | sev | how | finding | fix |
|---|---|---|---|---|
| R2-23-1 | Med | run | The web client has no limit on a picture's pixel size (`server.svelte.ts:2634-2672` check hash and type only). A 48 KB PNG of 20000×20000 costs about 2.1 GB of renderer and GPU memory and 2.3 s; ten take 12 s. Avatars and server icons are plain `<img>` and have the same hole. Native caps at 8192 px a side; not a Known gap | `pictureSize(bytes)` in `files.ts`, refuse over 8192 px a side in `checkedBlob`; fetch avatars as checked blobs or list the gap; a step in `e2e/render.mjs` |
| R2-23-2 | Low | run | A link's userinfo is shown as typed: `https://accounts.google.com@evil.example/signin` shows Google and goes to evil.example (`markup.ts:132-146`) | Build the label from the parsed host when there is userinfo; same in native `ui/markup.rs` |
| R2-23-3 | Low | read | A lying server's reaction "emoji" can be any 64 characters (`frames.ts:319`, `:511`); it is drawn in chips, the inbox and OS notification titles, the last two without direction isolation | `isEmoji` in `frames.ts`, the server's rule |

No HTML sink anywhere; colours, link rules, CSP and `e2e/render.mjs` hold;
90 s of markup fuzzing found nothing.

Ideas: prefix notification tags with the server; one shared
`MAX_PICTURE_SIDE` in `proto/` for server, native and web.

Seen in passing: `frames.ts:122` lets a server raise the name limits to 1000
characters (area 22).

## 22 Web client: state and protocol against a lying server

| id | sev | how | finding | fix |
|---|---|---|---|---|
| R2-22-1 | Med | run | A text channel can be listed under a conversation's id (both are 24 hex; the signed string names the id, not the kind). What its author signed for everyone then shows, verified, as a private message to one person, and the reverse. A `dm` frame or a resync `ready` also turns a loaded channel, log included, into a conversation (`server.svelte.ts:1117-1132`, `1774-1782`, `1355-1372`). Known gap 31 lists only the core half | Refuse a `dm` for an id held as a channel, or drop its log first; the real fix is to sign the kind (message string v3) or give conversation ids their own form; list the web half under Known gaps; a case in `hostile-server.check.mjs` |
| R2-22-2 | Low | run/read | An older or jump page with one id twice keeps both (`onHistory`, `'around'` and `fresh`); the keyed `#each` in `Chat.svelte:752` then throws in production and the channel shows "could not be shown" | Dedup by id in every branch, sort `'around'` by `seq` |
| R2-22-3 | Low | run | The R10-9 edit-order guard (`server.svelte.ts:1210-1225`, from `b3e3523`) compares against an edit nobody verified: a forged edit dated far ahead replaces signed text and the author's real later edit is refused for the session | Order against the last edit that verified, or check the edit before it is written |
| R2-22-4 | Low | read | CI runs neither `e2e/hostile.mjs` nor `render.mjs` nor `voice-local.mjs` (`ci.yml:123-124`); all pass today | Add the lines (area 29) |
| R2-22-5 | Info | run | A full live log drops one message per arrival; the "a page at a time" splice after it is dead code; 0.134 ms a message against 0.029 ms | Drop a page when over by one, then trim |
| R2-22-6 | Info | read | Leftover caps: `MEMBERS_MAX`, `FORMER_MAX` unused; the cap in force is 200 000 where fix-10 says 100 000; live reactions 64, fetched 20 | One name and number per bound; correct the docs |
| R2-22-7 | Info | read | A frame over 16 Mi characters is dropped without a word; an over-large `ready` (near 130 000 members) ends as a timeout | A clear error in phase `auth` |

Measured: one signature check 1.64 ms (noble 0.97 ms, torsion check of R
0.61 ms; WebCrypto 0.17 ms); a full log of 2000 costs 3.5 s of checks; `ready`
with 1000 channels and 100 000 members 821 ms. State handling is cheap; the
checks dominate by 10 to 60 times.

Ideas: cofactorless check, 35 % off (= R2-15-7, R2-16-9); WebCrypto for the
equation in an async queue, only if that is not enough; one `merge(log, page)`
for all four branches of `onHistory`.

## 18 Native: audio, video, capture, sounds

| id | sev | how | finding | fix |
|---|---|---|---|---|
| R2-18-1 | **High** | run | A 4 KB WebM soundboard file aborts the native client: symphonia's MKV reader allocates an element's claimed size (2^40) before reading (`symphonia-format-mkv-0.5.5/src/ebml.rs:480`); an abort passes `catch_unwind` (`sounds.rs:46`). A WAV LIST/INFO chunk does the same with 4 GB under a memory limit. The server passes both on by magic bytes alone (`media.rs:27`). Any member with a sound slot can do it to everyone who presses the pad | Walk the container's own lengths before the probe (EBML and RIFF, as `mp4_boxes` does); the same on the server (`webm_sound_fits`, `wav_sound_fits`); sturdier: decode in a child process with `RLIMIT_AS`; both files as tests and fuzz corpus |
| R2-18-2 | Low | read | Outside a call the first game sound after 2 s of quiet is lost (queued before the card opens, dropped after 150 ms), and opening the card stalls the `net` thread for every server for up to 3 s (`net.rs:2000-2066`) | Open in a task that is not awaited; start a clip's clock at its first heard mix |
| R2-18-3 | Low | read | The stage is keyed by user, not track: two screen tracks of one user alternate, and the end of either blanks the other (`stage.rs`, `net.rs:3141`) | Key by track; no second decoder for a user with a live track |
| R2-18-4 | Perf | run | A decoded 4K frame takes 36 ms to become pixels (24 ms YUV→BGRA, 12 ms BGRA→RGBA in the stage), more than a frame at 30 fps; 1080p 6.4 ms | Write RGBA at once (saves a third); reuse the output buffer; SIMD |
| R2-18-5 | Info | read | A packet marked not contiguous is decoded twice and charged once: 3× real time a track, not 1.5× | Charge twice, or skip FEC when the queue is full |
| R2-18-6 | Info | read | `share_sound::links` clones nodes × ports JSON objects every 2 s | A map per dump |
| R2-18-7 | Info | read | Starting a share unloads every `schatter_share` sink, another running instance's too | Name the sink with the pid |

All of round 1's R13 fixes hold. Docs: "what a file says a decoder allocates
by is checked first" is true of the decoder, not the demuxer.

## 19 Native: UI, hostile content, parity with the web client

| id | sev | how | finding | fix |
|---|---|---|---|---|
| R2-19-1 | **High** | run | The picture cache thrashes from 401 faces in one drawing: `Pictures::want` (`ui.rs:436-446`) evicts by count what the same drawing just asked for, so every drawing of a member list with more than 400 avatars fetches all of them again, without end (401 faces: 401 fetches a drawing). Fix-08's `PICTURE_KEPT` and its two tests were lost in merge `6f09ba4`; `fixes/08-native-net.md:234-262` describes code that is not on main | Skip entries wanted in this drawing or the last few seconds; answer the placeholder when nothing can go; bring the test back; correct the fixes doc |
| R2-19-2 | Med | run | `every_key_the_window_asks_for_is_there` fails on main: the person card shows raw `people.lossUp`, `people.lossDown`, `people.sentInAll`, `people.receivedInAll` (`members.rs:328-339`; the web renamed them in `b82e95e`). Unseen because `native.yml` runs only by hand or on a tag | Use the new keys; run the word check in `ci.yml` when locales change |
| R2-19-3 | Med | read | Namesakes are not told apart in chat, the member list or ephemeral rows; the web tags them with the start of their key (`nameTag`, `91ce828`). Someone who takes the owner's name cannot be told from the owner | Port `nameKey`/`sharedNames`; the tag in `MsgRow`, member row, `EphRow` |
| R2-19-4 | Med | read | Native does not know the `regular` role: removing a moderator or admin makes them `member`, two steps down (`members.rs:451`, `479`); no make or remove regular; guests not folded | `has_regular()` as on the web; demote to `Regular`; the two menu items |
| R2-19-5 | Low | read | A picture that arrives does not rebuild the rows: faces and thumbnails in chat stay blank until something else rebuilds (`ui.rs:1281-1283`) | Rebuild on `Update::Picture` once a batch, or look pictures up while drawing |
| R2-19-6 | Low | read | The file browser sorts up to 10 000 entries on every view with a `to_lowercase` per comparison (`dialogs.rs:2603-2612`) | `sort_by_cached_key`, or sort once per change |
| R2-19-7 | Info | read | An ephemeral id is stored cut to 64 characters while core takes 128 bytes: lookups by the full id miss, two long ids can share a row key | Refuse ids over 64 |

Round 1's R15-2 to R15-10 hold. Ideas: a line in the PR template for parity
with native on every web component change (all but R2-19-1 are web changes of
1 to 5 December that native did not follow).

Seen in passing: other merges of fix branches may have dropped files the same
way as `6f09ba4` (area 32; compare R2-07-2).

## 33 Running a server

Done, not only read: release build, an upgrade from schema 13, Docker's final
stage, `faketime`, a full disk, damaged pages.

| id | sev | how | finding | fix |
|---|---|---|---|---|
| R2-33-1 | **High** | run | An empty or wrong `schatter.db` deletes every uploaded file at start: `Db::open` takes it as a new server, the R06-4 sweep (`lib.rs:150-171`, `files.rs:122-160`) unlinks every file the empty `blobs` table does not name, and a new server key and claim link are made | Refuse to start when the database has no `server_key` but `files/` holds anything; the sweep moves to `files/orphaned/` or stops above a share of what is there |
| R2-33-2 | Med | run | No backup is documented, and `cp schatter.db` while the server runs copies a database with no tables (4096 bytes; the data is in the WAL). Restoring it leads to R2-33-1. The image has no `sqlite3` | A "Back up and restore" section; better `schatter --backup <dir>` (`VACUUM INTO` plus hard links of `files/`, about 40 lines) |
| R2-33-3 | Med | run | Nothing locks the data directory: a new binary migrates the live database 13 → 16 before it finds the port taken, and the old server then cannot start again; on another port two servers run on one database, budgets doubled, and one's sweep can delete the other's upload in progress | `flock` on `data/schatter.lock` first in `Server::bind` |
| R2-33-4 | Med | run | After a clock that ran ahead is fixed, members stay at their daily text and upload limit until real time catches up (`db.rs:571-581`, `1903-1910`; from the R05-8 fix) | Keep the count only for a day not more than one ahead |
| R2-33-5 | Low | run | With the server's clock off, clients are told their clock is wrong (ephemeral, `ws.rs:3258`), and a 10-minute timeout is refused as "at most 28 days" (`ws.rs:2246`) | Word both as a difference; warn in the log when signed times are far off |
| R2-33-6 | Low | run | A claim link made under a clock that ran ahead stays valid after the fix (`lib.rs:108-113`) | A future stamp counts as stale |
| R2-33-7 | Low | run | A damaged table is found only by logins: the server starts, every login gets "Internal server error" (`quick_check` on 1.57 GB: 30 s cold) | `schatter --check`; one `error` line at the first `malformed` |
| R2-33-8 | Low | run | `SCHATTER_OPEN=`, `=1`, `=yes` stop the server, against "an empty value counts as not given"; the image's health script reads `1`/`yes`/`on` as on | `BoolishValueParser`, empty as unset; or correct the docs |
| R2-33-9 | Low | run | Start-up errors without path or cause: `disk I/O error` on a full disk, `malformed`; a host directory the container cannot write gets the advice `chmod 700` | Context with the path on each step of `Db::open`; name the user on permission denied |
| R2-33-10 | Low | run | Logs carry ANSI colour codes into files, `docker logs` and journald (`main.rs:9-19`) | `.with_ansi(stdout().is_terminal())` |
| R2-33-11 | Info | run | `useradd --create-home` puts `.bashrc`, `.profile`, `.bash_logout` into the data volume (`Dockerfile:39-41`) | `--no-create-home` |
| R2-33-P1 | Info | run | Migrating 1.34 GB (2M messages) takes 8.0 s and 2.3× the space, with nothing logged before the copy | A line before the copy |

Measured too: start with 20 000 files 65 ms; stop 4 ms idle (the close has no
code; 1012 would tell clients to come back); a full disk at runtime leaves the
process up and the database whole.

Ideas: an "Operating" section in the README (backup, upgrade and its space,
logs, a systemd unit, what a full disk or a wrong clock look like); warn at
start when the storage quota exceeds the free space; a `server_full` error.

Not run: the full `docker build` (registry limit and blocked mirror in the
sandbox); the final stage was rebuilt on another base.

Seen in passing: a plain start offers voice on loopback and the Docker bridge
address to remote clients (area 05).

## 08 Server: who may see what

| id | sev | how | finding | fix |
|---|---|---|---|---|
| R2-08-1 | Low | run | A `read` past the newest message goes to all of the member's devices though the mark did not move (`ws.rs:1480-1494` drops `changed` from `set_read`); rule 5 | Send to all only when `changed` |
| R2-08-2 | Low | read | `voice_kick` audit entries (`scope: None`) go to every moderator, which tells them someone sat in a voice channel they cannot see, what the R07-6 refusal hides (`ws.rs:2394-2407`, `3846`) | Write the entry with `audit.about(&channel)` |
| R2-08-3 | Info | read | Group names and who is in each go to every member; a hidden channel's view list by group is thereby public; not documented | Say so in "Who may see what", or send `groups` only to the member and admins |
| R2-08-4 | Info | read | A download begun before access was taken away streams to its end (2 GB: about 12 minutes after a kick or ban; `web.rs:342-456`) | A generation counter per member, looked at every N chunks |
| R2-08-5 | Perf | run | `ready` for a plain member costs about 21 ms at 500 channels with lists (about 11 000 queries: 8 `can` per channel); reading `channel_acl` once gives the same bytes in about 8 ms. Gap 12's "7 ms a person" is 21 ms on such a server: a resync of 300 online is 6 s of the turn | One `Lists` value that `allowed()` and `ready_for` decide from (about 30 lines in the prototype) |
| R2-08-6 | Perf | run | Every frame in a channel with a view list reads all members (`App::viewers`, `app.rs:838`): 2.9 ms a message against 0.9 ms in an open channel, at 1000 members, inside the turn | Cache `db.users()` or the viewer set; drop it on resync, admission, leaving, `close_user` |

Everything else in fan-out, `ready`, refusals, voice, tables and audit held;
round 1's R07 fixes hold.

Ideas: a `channel` or `groups` frame instead of a resync for renames, topics,
positions and colours; blocks that the blocked cannot tell (a product decision).

Seen in passing: a second login of the owner took 365 ms in three of four runs
(area 10, not chased); every historic `@everyone` counts as an unread mention
for a new member (`db.rs:2809`).

## 11 Server: concurrency

| id | sev | how | finding | fix |
|---|---|---|---|---|
| R2-11-1 | Med | run | A reconnect storm after a restart collapses: logins wait for the turn without a limit and are served after the client gave up (`ws.rs:118-125`; clients give up after 15 s). To `ready`: 1000 members 4.1 s at the last; 2000: 21 s, 381 over 15 s; 3000: 57 s, 1677 over. With web-like retries at 3000: 1375 in, 1625 gave up for good, nobody in after 15.1 s. A login costs 4/10/19 ms of the turn at 1000/2000/3000; the server used 1.3 of 4 cores | `select!` between the turn and the stream, drop a login whose socket closed; past about 10 s refuse with `busy`; better: `ready` from a snapshot outside the turn, a longer client wait once `challenge` came |
| R2-11-2 | Low | read | The voice relay takes one turn per engine event (`lib.rs:233-244`): a join's 49 offers each wait behind the whole queue, about 8.6 s for the last under gap 12's load; the event channel is unbounded | Drain what is ready (up to 64) in one turn |
| R2-11-3 | Low | read | A finishing upload is counted nowhere between its ticket leaving the map and `finish_upload` (`files.rs:460`, `484-498`): a `file_begin` in that window passes the quota by one file | Keep the entry, marked finishing, until the commit |
| R2-11-4 | Info | run | Shutdown is not graceful for WebSockets: `serve` returns 1 ms after the signal; queued frames and `Leaving` tasks are dropped; the 5 s grace has no effect. Nothing is left inconsistent | Count the tasks, a "stopping" flag, wait for writers |
| R2-11-5 | Info | read | A panic in `enter` after `register` leaves the session registered for good (`ws.rs:195-218`; `Leaving` exists only once `enter` returns). No panic path found today | Create the guard right after `register` |
| R2-11-6 | Info | read | `Outbox::push` counts a frame into `backlog` when the receiver is gone (`app.rs:61-69`) | `fetch_sub` on a failed send |

Held: no await under the turn, no lock-order inversion, admission in one turn,
presence and voice changed only in the turn, purge in batches.

Ideas: one owner (`CancellationToken`) for the background and connection tasks.

## 03 Server: roles, moderation, settings, cases, desktop download, sounds

| id | sev | how | finding | fix |
|---|---|---|---|---|
| R2-03-1 | Low | run | A ban that repeats the ban in force is written to the audit log again and rewrites `bans.at` (`ws.rs:2280-2355`); rule 5 | Compare with `active_ban`, answer `unchanged` as `Timeout` does |
| R2-03-2 | Low | run | A moderator's `block_addr` locks out the owner and admins who share the address (household, NAT, one /64) for 24 h (`ws.rs:443` checks the address before the key), and an unban does not lift it; only a restart does | Check the block after the key is known and let moderators and above through; key blocks by user, `Unban` removes them |
| R2-03-3 | Low | run | Handing the server to a timed-out member leaves an owner nobody can free for up to 28 days (`ws.rs:2186-2213`); only `--reset-owner` helps | Refuse `role: owner` for a timed-out member, or clear the timeout in `set_owner` |
| R2-03-4 | Low | run | `case_wear` fans a `member` frame out to everyone on the `cases` budget (20, then 0.5/s) where a picture change has 3, then 0.2/s: 18 frames against 3 in the test | Take from `budgets.profile` too when the wear changes something |
| R2-03-5 | Low | run | A kick or ban reason is cut at 300 bytes for the person it is meant for: 129 of 200 Cyrillic characters (`ws.rs:2276`, `2349`) | Build that error with room for the whole reason, or send it as its own field |
| R2-03-6 | Low | run | A clock set back across midnight gives a second day of cases (4 + 4 + 4; `cases.rs:163`) | `if day > self.day` |
| R2-03-7 | Info | read | A purge in batches goes on after the ban is lifted (`ws.rs:3773-3800`) | Stop when `active_ban` is gone |
| R2-03-8 | Low | run | A moderator's `audit_get` parses up to 5000 hidden entries in full inside the turn: 24.5 ms a page at 4 kB entries, 4.3 ms at 150 B (`ws.rs:974-1003`, `3836`) | Deserialize a borrowed `{k, channel}`; better a `kind` column filtered in SQL |

Ideas: a `soundboard` frame instead of a resync for all on every sound change
(R2-03-9); `is_emoji` takes lone tag characters and skin-tone modifiers that
show nothing (R2-03-10, gap 16); `Schatter-00.1.0.AppImage` is listed but the
app ignores it (R2-03-11); Range and a byte budget per address for `/desktop/`
(R2-03-12, -13).

Authority, ranks, no-ops (but the ban), input handling and the desktop
download held; the protocol suite passes (173).

## 27 Web client: usability, accessibility, languages, copy

Driven in Playwright Chromium (desktop, phone, touch), German and English,
light and dark, with axe-core.

| id | sev | how | finding | fix |
|---|---|---|---|---|
| R2-27-1 | Med | run | Server error text is English and shown as it is in the German UI ("You are sending messages too quickly." under each refused message; invite, voice, poke, notice, login errors: about 137 sentences from `ws.rs`; `server.svelte.ts:1425-1498`). It also lets a server put its own words into the UI | A `core.err.<code>` table, the server's text as fallback; `i18n.check.mjs` lists the server's codes |
| R2-27-2 | Med | run | Emoji names and search are English only: "herz", "lachen", "daumen" find nothing; screen readers announce English names (`emoji.json`, `EmojiPicker.svelte:38-56`) | CLDR annotations per locale in the picker's lazy chunk (60 to 80 KB a language) |
| R2-27-3 | Med | run | A dialog opened from a menu gives focus to `<body>` when it closes (the menu item it remembered is gone; `Modal.svelte:42-46`); the emoji picker restores nothing (`actions.ts:19-24`) | Fall back to the menu's opener when `!previous.isConnected`; one e2e step |
| R2-27-4 | Low | run | To a screen reader, follow-up messages in a group have no author and no time (`Chat.svelte:776-790`) | A visually hidden head on those rows |
| R2-27-5 | Low | run | The emoji picker is about 1920 tab stops, no arrow keys; Enter in the search picks nothing | Enter picks the first match; one tab stop with roving `tabindex` |
| R2-27-6 | Low | run | On touch every message carries its toolbar on its own row: 59 px a line instead of 27; icons at 2.96:1 (`Chat.svelte:1155-1169`) | Show the toolbar for the tapped message only |
| R2-27-7 | Low | run | The composer's focus ring in dark mode is 1.38:1 (`Chat.svelte:1477-1479`) | `var(--accent)` |
| R2-27-8 | Low | read | `role="menu"` popovers (server menu, file menu) do not take focus or arrow keys; only `PersonCard` does | One roving-focus action in `actions.ts`, or drop the roles |
| R2-27-9 | Low | read | Connection state and "not sent" are in no live region (`ConnState.svelte:30-70`) | `role="status"` |
| R2-27-10 | Low | run | Each message adds 4 to 5 tab stops (61 for 12 messages); nothing skips the log | One tab stop for the log, or F6 between regions |
| R2-27-11 | Info | run | New servers start with English channel names (`lib.rs:180-181`) | A `--language` flag, or name them in the claim dialog |
| R2-27-12 | Info | run | "Bild auswählen" beside "Kartenbild wählen"; no `main` on the welcome page; a second `banner` while a modal is open | One verb; `<main>`; a `<div>` for the modal's head |

Held: axe finds no violation, contrast included, in the main views; 997 texts
in both languages; no overflow in German at 390 px; the modal traps focus.

Ideas: unread count and channel in the document title (5 lines); one "send the
rest" after a refused burst; absolute time reachable by touch and keyboard.
R2-36-2 confirmed.

## 13 Core: state, voice, identity, HTTP, ephemeral, address

| id | sev | how | finding | fix |
|---|---|---|---|---|
| R2-13-1 | **High** | run | `deleted.by` is copied into `Log::removed` with no length check and no budget (`state.rs:484-498`, `712-723`; `Frame::fits` does not list `Deleted`): 64 removals a log, each up to a frame of 16 MB; 256 MB measured in one log, across 2000 channels and 10 000 conversations. R10-1 again, through a field fix-07 added | `Frame::Deleted` in `Frame::fits` (`channel`, `id`, `by`, `sig` ≤ `MAX_ID`); `State` stores `by` only when it fits; tests in `hostile.rs` and `damaged.rs` |
| R2-13-2 | Low | run | Live messages past `MAX_LOG` drop the oldest without setting `more_before` (`state.rs:387-393`): on an honest server native then shows "start of channel" and cannot scroll back | `if trim(log) { log.more_before = true; }` |
| R2-13-3 | Low | run | The R10-9 edit order is bypassed after one forged edit: the message is unverified, no `ts` is held, and an older signed edit or the original sent again is taken as verified (`state.rs:707-709`). The web has the mirror (R2-22-3) | Keep the newest verified edit `ts` apart from `verified` |
| R2-13-4 | Low | run | `Voice::bounded` keeps each `a=mid` whole while str0m reads 16 characters: 510 offers with 400 kB tails held 210 MB in one call (`voice.rs:367-371`) | Store `Mid::from(mid)`, or end the call on a mid over 32 bytes |
| R2-13-5 | Info | read | `ephemeral::Seen` evicts across authors: one author's flood pushes out others' entries, which a server can then hand out again (compare R2-12-1) | A quota per author |
| R2-13-6 | Info | read | The offer bucket counts every renegotiation; an honest busy room could come near "too many offers" (not measured) | A larger burst |
| R2-13-7 | Info | read | `State::apply(Frame::Server)` and `State::new` take `server` and `me` without `fits()` | Check there too |

Measured: a chunked body in 1-byte chunks costs 180 ns a chunk, linear and
bounded. fix-07's other bounds hold; core tests pass.

Ideas: IDNA for non-ASCII host names in addresses.

## 21 Games and tables

| id | sev | how | finding | fix |
|---|---|---|---|---|
| R2-21-1 | Low | read | A game ended from outside (connection lost, tables off, taken off the table) keeps running in both clients: Schrottdrift frames at 60 Hz, draws, plays sounds and takes input until the panel is closed, one core busy (`session.svelte.ts` `end()`, `native/src/play.rs:146`, `ui/game.rs:279`) | Web: `worker.terminate()`, ignore pictures and sounds once `over`; native: stop the handle in `Play::end`, skip `look()` |
| R2-21-2 | Info | read | Gap 21 says a silent player's turn ends after 30 s; since `TURN_MS` is 30 s it is 40 s (`ARCHITECTURE.md:2061`) | Correct the line |
| R2-21-3 | Low | run | `Tables::join` scans every seat: 65 µs a refused join at a full server (16 384 seats), in the turn; 100 members spamming cost 65 ms a second. `table_send` 2 µs; `all_seats` 1.8 ms a resync | A map from user to their (at most four) tables |
| R2-21-4 | Info | read | Schrottdrift's noise test never reaches a waiting drone, so random `guide` bytes are tested only before one flies; the code read as bounded | Run the noise loop after a launch |

Held: both game modules rebuild byte for byte; game, table and host tests
pass; R14-1 to R14-7 hold; the new `guide` command and sounds are bounded.

Ideas: end a finished game's thread in the host; one generated table of sound
kinds for both hosts.

## 25 Desktop shell: Electron

Run under Xvfb, dev app and a packaged `linux-unpacked` build.

| id | sev | how | finding | fix |
|---|---|---|---|---|
| R2-25-1 | Med | run | A server down for more than about 91 s is given up for good (`retry.ts:5` `RETRY_LIMIT = 8`; `server.svelte.ts:993-1003`): an app in the tray stays offline all day, the tray shows nothing, every mention is lost. A two-minute upgrade is enough (150 s outage: still offline 90 s after the server was back). Compare R2-11-1 | After giving up on a server reached before, keep trying slowly (every 5 minutes with jitter); retry on window show and `powerMonitor` resume; a third tray icon for "offline" |
| R2-25-2 | Low | run | Nothing handles a crashed page process: blank window, stale tray, no notifications (`main.js:665-697`) | `render-process-gone` → reload, limited; a check in `--auto` |
| R2-25-3 | Low | run | `APPIMAGE` from the environment is believed (`main.js:40`, `299`): a Schatter not run from its AppImage but started from a program that is one writes that program into its desktop entry, and an update would overwrite that program's file (second step read) | Believe it only when `execPath` lies under `APPDIR` |
| R2-25-4 | Low | read | Electron three patches behind again (44.11.6; 44.12.2 of 2026-12-08); `npm audit` does not see it | Bump; a step in `audit.yml` or Dependabot for `electron` |
| R2-25-5 | Low | read | The Windows package's fuses are never read: `check.mjs --packaged` runs in the Linux job only (`release.yml:46`) | Run it in the Windows job |
| R2-25-6 | Info | run | Hidden in the tray the app uses 4× the CPU of when shown (1.47 against 0.34 s a minute); `visibilityState` stays `visible` after `win.hide()`. Xvfb only: check on a real desktop | Compare minimised; upstream |
| R2-25-7 | Info | read | `share-audio` is not serialised: overlapping calls leak a 2 s `pw-dump` timer or leave the sink on (`main.js:144-191`) | One promise chain |
| R2-25-8 | Info | read | The desktop entry's `Exec` does not escape `%` (`main.js:39`) | `%%`, doubled backslashes |
| R2-25-9 | Info | read | Docs: `ARCHITECTURE.md:762` says the release does not run `check.mjs --packaged` (it does); `:2219` says on the AppImage (it is `linux-unpacked`); fix-11 lists R18-10 as open (it is fixed) | Correct the lines |

Held: `check.mjs` 25 of 25; fuses on the packaged build; launcher switches
start nothing; no spell-check dictionary is fetched; update checks.

Ideas: start at login (off by default); a hint where GNOME shows no tray icon;
one `pw-dump --monitor` instead of 30 processes a minute.

Seen in passing: `caseClock` (`server.svelte.ts:508-513`) wakes the page every
second per connection, also in the tray and on servers without cases.

## 29 Build, CI, release, dependencies, Docker

No Docker daemon in the reviewer's container: the image was not built.

| id | sev | how | finding | fix |
|---|---|---|---|---|
| R2-29-1 | **High** | run | serde_json 1.0.154 (root lock) and 1.0.145 (native lock), RUSTSEC-2026-0650: a `Value` whose key is the RawValue marker is parsed again with a fresh depth budget, so nesting overflows the stack, an abort and not a panic. `ServerInfo.desktop: Option<Value>` (`core/src/wire.rs:501`) rides in `challenge`, the first frame, parsed before `fits()` and before the server proved its key: a 52 KB frame aborts core and native on a 2 MiB stack (`native/src/net.rs:641`). The server holds only because client text that becomes a `Value` is capped at 4096 bytes (about 10× margin) | `cargo update -p serde_json --precise 1.0.157` in the root, `native/`, the fuzz and attack locks (within both MSRVs; tried in the root); a case in `hostile.rs` and `damaged.rs`; type `desktop`/`native` as structs |
| R2-29-2 | Med | run | The weekly `audit.yml` has been red on `main` since 2026-12-07 and nobody hears it: Dependabot alerts are off, `main` is unprotected, PR audits run only when a lock changes | Owner: turn on Dependabot alerts and security updates, protect `main`; a step that opens an issue on a failed scheduled audit |
| R2-29-3 | Med | run | CI's Rust floats with the runner: Rust 1.100 broke native clippy today with no code change (`mixer.rs:236`, a new lint; `fetch_update` deprecated at `net.rs:1122`, `3616`) | Pin the toolchain in CI and move it on purpose; fix the three places |
| R2-29-4 | Med | run | Nothing builds `native/` on a pull request (`native.yml` runs by hand or on a tag), so a change in `core/`, `proto/` or `server/` can break it unseen (compare R2-19-2). A cold check takes 125 s | A `native` job in `ci.yml`: fmt and clippy |
| R2-29-5 | Low | run | `e2e/hostile.mjs`, `render.mjs`, `voice-local.mjs` run in no workflow; together 18 s, all pass (= R2-22-4) | Three lines after `ci.yml:124` |
| R2-29-6 | Low | run | The `--locked` checks of `fuzz/`, `fuzz-core/`, `fuzz-markup/rust`, `attack/` run in no workflow (2 min, pass); their locks carry 3 to 5 advisories and differ from the root in 11 to 13 shared crates | One CI job; a version guard like `native-lock` |
| R2-29-7 | Low | run | The committed game `.wasm` files are never rebuilt in CI: a consistently swapped blob passes every check. Both rebuild byte for byte today (11 s, 14 s) | A job running `games/*/build.sh --check` |
| R2-29-8 | Low | run | Electron locked at 44.11.6 (= R2-25-4); desktop `npm audit` grew from 6 to 11 moderate, build-time only | Bump; `.github/dependabot.yml` |
| R2-29-9 | Info | run | ecdsa 0.17.0 is yanked with an advisory for P-521 only; no `p521` crate in any lock | Bump with serde_json |

Measured: CI takes 5.6 minutes wall, 21 runner minutes, nothing cached; every
Rust job compiles the whole tree cold, four times a run.

Ideas: `Swatinem/rust-cache` pinned by SHA, saving on `main` only; a cache
mount in the Dockerfile; one lock-hygiene job for all locks; publish the server
image on a `server-v*` tag (the repository is public now; no release or tag
exists); `audit` as part of `ci`.

Held: actions pinned by SHA, permissions, no untrusted input in `run:`, MSRV
steps, Dockerfile bases pinned by digest.

Seen in passing: no fuzz dictionary holds the RawValue marker (area 30); the
Windows `schatter-audio` test binary died without a summary in native run
49520380482 (not chased); `Value` is also parsed at `core/src/verify.rs:169`,
`ephemeral.rs:126`, `native/src/ui/chat.rs:559`.

## 35 The clients against each other and across versions

The old side is `b8fd48b` (2026-12-01): server, web client and native, built
in a worktree.

| id | sev | how | finding | fix |
|---|---|---|---|---|
| R2-35-1 | Med | run | `ChannelKind` has no `#[serde(other)]` (`core/src/wire.rs:16`; `Role` got one in `91eade6`): one channel of an unknown kind makes core refuse the whole `ready`, so no native client of today can log in to a newer server that adds a channel kind. The web drops only that channel | `Unknown` with `#[serde(other)]`, dropped in `Ready::mend`; lines in `damaged.rs` and `hostile.rs` |
| R2-35-2 | Low | run | `e2e/smoke.mjs` and `native/interop.mjs` cannot run against a server from before `regular`: they wait 30 s for the guest fold (`smoke.mjs:56-59`) | Copy `older.mjs`'s `openGuests` |
| R2-35-3 | Low | read | The per-feature loop of `older.mjs` (the R16-14 fix) checks nothing for `act`, `presence`, `codecs`, `archive`, `poke`, `cases`, `regular`; `table` is never left out; `FRAMES.cases` lists frames that need no `cases` | Open a person card and a conversation in `look()`; more `SHOWS` entries; one round with tables on |
| R2-35-4 | Low | read | Native and core never run against a server with fewer features, and native's checks differ from the web's: no `msg2` rule in `has` (`ui.rs:264`), channel create, invite, role, rename always sent as `act`, no `dm_archive`, `dm.archived` ignored | Take the `msg2` rule into `has`; check `act`; a native e2e with `--only-features` |
| R2-35-5 | Low | read | Interop crosses one plain message each way; edits, replies, mentions, reactions, deletions, ephemeral messages, pokes, conversations and files never pass web↔native, though each side checks them with its own code | Steps 1c to 1j both ways |
| R2-35-6 | Info | run | Server behaviour fixes get no feature name: against the 12-01 server a watcher's picture froze after a codec change in 1 of 2 runs (fixed server-side in `0886494`) | Re-watch a share that stood still 2 s after a codec change, or name such fixes |

Held, all run: current web against the 12-01 server 111 of 111 smoke steps
(with the R2-35-2 change), current native against it 24 of 24; the 12-01 web
and native against the current server 107 of 107 and 24 of 24. The server
sends 47 kinds of frame and both clients know all of them.

Ideas: a CI job across versions (about 8 minutes of tests); one generated
frame table checked against `wire.rs` and `protocol.ts`.

## 10 Server: performance and scale under load

Release build, seeded databases, load generator on the same 4 cores over
loopback (latencies are upper bounds). Cases: 300 members all online; 2000
all online; 50 members with 500 channels; 6000 members with 200 or 600 online.

| id | sev | how | finding | fix |
|---|---|---|---|---|
| R2-10-1 | **High** | run | Every WebSocket keeps a write buffer as large as the largest frame it was ever sent, its `ready`, for the life of the connection (tungstenite's `out_buffer` reserves and never shrinks; `web.rs:211` bounds only the flush). 67 kB `ready` → 90 kB a connection; 492 kB → 485 kB; 6.57 MB → 6.8 MB: 984 MB at 2000 online, 4.08 GB at 600 online of 6000 members, about 28 GB at the 4096-connection cap. `malloc_trim` frees nothing. A member's 8 connections pin 53 MB there | Send large frames as fragments, or reallocate the buffer after one over 1 MB (tokio-tungstenite directly, about 40 lines); upstream `shrink_to`; a smaller `ready` (gap 6) |
| R2-10-2 | **High** | run | A resync costs O(online × members × connections) inside the turn: 28 to 29 s at 2000 online (943 MB sent), 16.5 s at 6000 members with 200 online; every request, login and voice signal waits. Cause: `App::members` asks `hub.here` per member, a scan of all sessions (`app.rs:787-794`, `260`), and `resync` builds the same member list once per person online (`ws.rs:638-668`). The `actions` budget allows 30 at once: 15 minutes of freeze | Build the online set once and the member list once per resync: 29.3 s → 9.5 s with the reviewer's two-part patch; then serialize the member list once |
| R2-10-3 | Med | run/read | Changes that alter nobody's view still send everyone a whole `ready`: topic, channel rename or move, group create, rename, colour, every soundboard change (`ws.rs:2546`, `2602`, `2634`, `1176-1252`). Same as R2-08's idea and R2-03-9 | `channel`, `groups` and `soundboard` frames, behind a feature name |
| R2-10-4 | Med | run | Every frame into a restricted channel reads the whole member table (= R2-08-6): 67 to 72 ms at 6000 members; ten members writing at their allowed 2/s put everyone's requests at p50 621 ms | Keep role and groups in `Session`, decide for the sessions in memory |
| R2-10-5 | Med | run | `ready` is built in the turn: 15.8 ms with 500 channels (= R2-08-5), 110 ms at 6000 members; 600 logins line up for 59 s (compare R2-11-1) | Read the lists once; `prepare_cached` for `users()` and `channels()`; a cached member list; later a read-only connection outside the turn |
| R2-10-6 | Low | read | Each 192 kB ephemeral piece asks `audience()`, the R2-10-4 query: an 8 MB file is 3 s of turn at 6000 members | Gone with R2-10-4's fix |
| R2-10-7 | Info | run | Gap 12's "about 7 ms for each person online" does not carry over: 1.9 ms at 300/300, 14.6 ms at 2000/2000, 82 ms at 6000 members | Give the formula and two points; correct "kept for one alone" per R2-10-1 |
| R2-10-8 | Info | run | Bringing 2000 members online sends 508 MB of `member` frames to those already there | A presence delta `{id, online}` |

Held: HTTP kept answering during a 29 s resync (p50 0.4 ms); no failure, panic
or log line under any load; open-channel fan-out to 2000 online reaches the
last receiver after 18.8 ms; SQLite writes show in no profile.

Ideas: an online index in `Hub`; the shared parts of `ready` serialized once
per change; role and list facts in memory; coalesce resyncs to one a second; a
`ready` that does not list everyone (gap 6); the harness as
`pressure scale` in `attack/`.

## 26 Web client: performance

Headless Chromium against a release server with a seeded database (members
and really signed messages), load from Node clients; long tasks, latency per
message, heap, DOM nodes, CPU profiles.

| id | sev | how | finding | fix |
|---|---|---|---|---|
| R2-26-1 | **High** | run | Every change to a log builds a new row object for every message (`Chat.svelte:59-73`), so the keyed `{#each}` evaluates every row and parses every `Rich` markup again. At 2000 rows one incoming message costs 225 to 255 ms of main thread; at 10 messages a second the tab falls 50 to 90 s behind and never catches up; at 1 a second it holds a quarter of a core | Keep a row object while its message, `head`, `day` and `before` are unchanged (a `WeakMap`, diff in the report): latency p50 at the cap 21.8 s → 50 ms; with `content-visibility` no long tasks. A Playwright step that bounds long tasks |
| R2-26-2 | Med | run | All 2000 messages of a log are in the DOM: 85 to 100 nodes and 10 listeners each, 170 to 210 k nodes and 93 to 114 MB heap; going back to such a channel freezes the tab 1.1 to 1.4 s | `content-visibility: auto` on `.msg` (measured; check scroll anchoring by hand); hold about 200 messages while at the newest end |
| R2-26-3 | Med | run | `Members.svelte:21-34` sorts every member through `$state` proxies whenever any member changes, list closed or not: one login elsewhere costs 70 ms at 20 000 members, 240 ms at 60 000 (38 ms on plain objects) | Sort a plain snapshot keyed to what changes the order |
| R2-26-4 | Med | run | The member list is not windowed: opening the guests at 20 000 members freezes 4 s (306 k nodes, 233 MB), at 60 000 27 s; the fold is remembered, so every later load pays | Window the list, or cap what is drawn |
| R2-26-5 | Med | run | The `@` picker filters and sorts every member on each key: 250 to 300 ms a key at 60 000 (`Chat.svelte:204-223`) | Lower-case once; keep the best 8 in one pass |
| R2-26-6 | Med | run | The server compresses no static file: a cold load moves 760 kB where gzip would move about 250 kB; 4.4 s to the first screen on 3G. `index.html` and `theme.js` have no `ETag` (= the bundle finding of round 2's earlier reports) | `.gz`/`.br` at build time served by `Accept-Encoding`, or `tower_http::compression` on the fallback; `ETag` from the embedded hash |
| R2-26-7 | Low | run | `grow()` forces a layout of the whole page on every keystroke: 50 ms a key with 2000 rows, 17 ms with 50 (`Chat.svelte:445-449`) | `field-sizing: content` |
| R2-26-8 | Low | run | The page-at-a-time trim in `insertLive` cannot run (= R2-22-5): at the cap every live message rewrites the array and drops the oldest row | One rule; a case in `hostile-server.check.mjs` |
| R2-26-9 | Low | read | Checked thumbnail `blob:` URLs are never released, up to 1 MB each; no cap on the web (native has 256 MB); not under Known gaps | Count per hash and revoke at 0, or an LRU by bytes; list it |
| R2-26-10 | Info | run | `ready` and first load by members: 250 kB / 2.5 MB / 7.4 MB at 2000 / 20 000 / 60 000; 0.34 / 0.63 / 1.35 s to the composer, 1.0 / 2.4 / 5.5 s at 4× CPU throttle | Gap 6 from the client's side |

Held: no leak over 200 channel switches and 60 dialog rounds; the log caps
hold; channels not in view are cheap; a live message in a short log arrives in
18 ms.

Ideas: split the bundle (both locales 110 kB, voice 51 kB, cases and games
48 kB, dialogs 37 kB: about 200 kB off the first load); the harness as
`e2e/perf.mjs`; `permessage-deflate` or a shorter member form for `ready`.

## 31 Live attack

A release server on loopback, one fresh server a scenario; the whole
`attack/run.sh`, then a scratch harness with voice peers that carry audio, a
UDP flood, a restart cascade and raw HTTP probes.

| id | sev | how | finding | fix |
|---|---|---|---|---|
| R2-31-1 | Med | run | The upload flood leaves the server four times bigger since the fix-04 merge `4fbec0a`: 50 uploaders 52 → 186 MB peak, 164 MB kept; 433 MB peak at 200. `off_the_runtime` (`files.rs:92`, `478`) uses `block_in_place`, which keeps replacing runtime workers; each new thread gets its own glibc arena and allocates 512 kB bodies there. With `MALLOC_ARENA_MAX=1` it mostly goes away. Nothing bounds pieces in flight across the server | `spawn_blocking(..).await` in `Tickets::put`; hand over the `Bytes` instead of `piece.to_vec()`; a server-wide semaphore on pieces; an RSS ceiling in the attack run |
| R2-31-2 | Low | run | The R24-5 restart stagger does not hold: a restart's rejoin costs everyone else a line, so thresholds a few lines apart set each other off. 2 stayers restarted 0.35 s apart; of 12, 7 dropped out within 3 s. The fix's test checks only the hash; `ARCHITECTURE.md:1771` does not hold | A connection back from `renegotiate` comes on the tracks the others already have; or its rejoin within 10 s does not count; an engine test with thresholds k, k+1, k+2 |
| R2-31-3 | Low | run | `PUT /api/upload/{unknown}?at=0` needs no login, is not counted per address (= R2-07-2), and runs `tickets.expire()` (a lock and a scan of every open ticket) each time: 174 000 a second from one address (`web.rs:111-114`, `538-541`) | Expire on `file_begin` and a timer only; count unknown tickets |
| R2-31-4 | Info | run | UDP flood at the voice port (gaps 3, 13), with audio measured: a datagram costs 1.5 µs of engine time with 10 in voice, 2.8 µs with 30. At 30 people 400 000 a second (320 Mbit/s) fills the engine's core: audio 182 ms late, 12 % lost; recovers within 10 s | A map from source address to peer; put the number in gap 3 |
| R2-31-5 | Info | run | `attack/results/2026-12-01.jsonl` cannot be fully reproduced from `attack/src`: "ping flood 3 s" is gone, and its `tables` row was measured with tables off | Note it, or restore the scenario |

Against 2026-12-01 the pressure numbers are otherwise the same; gap 12's
figures still describe the server. Held: HTTP/2 closed every way tried
(R24-1); the no-ops tell nobody (R24-2 to -4); budgets across reconnects
identical; nothing panicked and no attack added a log byte.

Ideas: the media-carrying peer, `udpflood` and `cascade` into `attack/`; a
six-minute `quick` mode of `run.sh` with pass or fail thresholds.

## 20 Native: performance and packaging

Release binary on Xvfb with a CPU Vulkan renderer against a real server on
localhost; `/proc`, `perf`, and 10 core clients posting 19 messages a second.

| id | sev | how | finding | fix |
|---|---|---|---|---|
| R2-20-1 | Med | run | The Linux release needs glibc ≥ 2.38 (`__isoc23_sscanf`, `__isoc23_strtol` from `aws-lc-sys`, built on Ubuntu 24.04): the AppImage will not start on Debian 12, Ubuntu 22.04 or RHEL 9. No minimum is documented. Shown by the symbol table; the start under an older libc could not be run | Build the release on `ubuntu-22.04` or in `debian:12`; an `objdump` gate on the highest strong `GLIBC_` symbol; name the floor in the README |
| R2-20-2 | Low | run | `libpipewire-0.3.so.0` is a hard `NEEDED`: without it the program does not start at all, though it is used only for Wayland sharing | `dlopen` at the first share, or list it as needed |
| R2-20-3 | Low | read | CI never starts the Linux release binary or the AppImage (only debug builds run); the Windows job does start its install | Start the AppImage 15 s under `xvfb-run`, expect `TRACE identity` |
| R2-20-4 | Med | run | Every change to the open channel rebuilds every row (`chat.rs:463` `make_rows`): 3 ms a message at 200 messages, 21 ms at 1900, 41 % of a core at 19 messages a second. 12 % of samples are `Debug`-formatting parsed markup to hash it (`chat.rs:2056-2065`), 10 % cloning the whole log (`518-528`). Every `Member` frame and every second with an ephemeral message in view rebuild too. Native's mirror of R2-26-1 | Hash `Rc::as_ptr(&blocks)`; iterate by reference; keep finished rows per message id and rebuild only what changed; a test that bounds the 2001st message |
| R2-20-5 | Low | run | In a call where nothing is played the echo canceller costs 7.8 % of a core (1.55 ms a frame; the docs say 0.3 ms): its delay search runs on silence | Skip it while the reference has been silent over 300 ms; correct the docs |
| R2-20-6 | Low | run | The Liquid metal theme draws without a cap for as long as its window is in front, used or not: 240 to 254 % of a core on CPU Vulkan (0 % minimized or behind). Not measured on a real GPU | Cap at 30 fps; rest after 10 s without input |
| R2-20-7 | Info | read | `build.rs` reruns on `.git/HEAD` only, so the build id in About goes stale after commits on one branch | Also the ref, or `.git/logs/HEAD` |
| R2-20-8 | Info | run | Clean release build 6 min 38 s (3.8 GB peak); one touched file 2 min 16 s in release, 5.4 s in debug; `native.yml` builds four times with no cache | `Swatinem/rust-cache` (= R2-29's idea) |
| R2-20-9 | Info | run | Binary 61.2 MB stripped, 25.9 MB gzipped; fat LTO with one codegen unit gives 52.5 MB at 12 minutes | A `[profile.dist]` for the tag build only |

Held: window mapped in 50 ms, online in 20 ms; idle 0.2 % of a core in the
default theme; memory flat to the 2000-message cap (177 → 194 MB); the gate
119 µs a frame as documented.

The reviewer writes that `native.yml` has never run; reviewer 29 lists runs of
10 and 15 December. Reviewer 29's is from the run list.

## 30 Fuzzing

All fifteen targets run 5 to 30 minutes each on nightly with `cargo-fuzz`,
three of them only after a local patch of the harness; about 4.5 CPU hours.
No crash, hang or broken invariant in server, core or markup code.

| id | sev | how | finding | fix |
|---|---|---|---|---|
| R2-30-1 | Med | run | The `http` target aborts on its first input since fix-01: its setup upload has no `ConnectInfo`, the new `counted` middleware answers 500 (`fuzz/fuzz_targets/http.rs:144-149`). All of `web.rs` and `files.rs` from the HTTP side went unfuzzed after round 1 | The two lines of `:299` in the setup loop (tried: 15 min, 532 000 requests, nothing) |
| R2-30-2 | Med | run | `markup_parse` dies at the first link with a non-ASCII host since fix-09 shows punycode (`fuzz-markup/rust/src/lib.rs:110`, `122`); the differential reports every such link as a difference (4805 in 30 s) | Allow a link that is `markup::shown` of a written address; compare with the web's `linkLabel(href)` |
| R2-30-3 | Med | run | `verify_sigs` dies after 6377 inputs since the R11 fix: its "an honest signature verifies" check ignores core's new field rules (`verify_sigs.rs:47-57`) | Assert it only when the rules hold, and the refusal when they do not |
| R2-30-4 | Med | run | Native `markup::parse` is quadratic in a non-ASCII host label (`punycode`, `native/src/ui/markup.rs:274-338`, from the R23-3 fix): a 3990-character link costs 32.5 ms against 0.05 ms for ASCII, 220 ms at 9990, on the UI thread. A page of 50 such messages freezes the window about 1.6 s | Refuse a label over 63 characters in `host_ok`; the shape in the linear-cost test |
| R2-30-5 | Low | run | Core `State` keeps a `ready`'s `me` and `file_key` without bounds (`state.rs:144`, `181`; `Ready::fits` is never called): a name of 100 kB and 5000 groups are kept (compare R2-13-7) | Refuse such a `ready` where `session.rs:260` checks the id; "everything kept fits" in `check_state` |
| R2-30-6 | Low | run | No CI job builds or runs a fuzz crate (= R2-29-6); fix-14's proposed job was not adopted, which is how the three dead targets went unseen for two weeks | The stable check job, and a nightly run of 60 s a target that fails on any artifact |
| R2-30-7 | Low | run | Server ephemeral file transfers, and fix-01's payment for them, are never reached by `session`: 0 of 5463 corpus inputs | One op that sends a signed `eph` with file `meta`, then its pieces |
| R2-30-8 | Low | read | `voice_sdp` can only send UTF-8 datagrams: STUN, DTLS and RTP never arrive, so core's `stun_request` filter and str0m's input path go unfuzzed | Hex-encode the datagram parts; seed a STUN request |
| R2-30-9 | Low | run | The `media` target does not call `media::picture` (WebP) or `mp4_sound_fits`; a scratch target over both found nothing in 15 min | Add the two calls and seeds |
| R2-30-10 | Info | read | `check_state` knows none of fix-07's bounds; `proto_strings`' injectivity check predates `one_line` and misses the case it was added for; still no handshake or UDP media target | Bring the checks up to the rules |

Ideas: commit the minimized corpora (about 1 MB); `#[cfg(fuzzing)]` re-exports
of the private validators and the media plane; the targets call the rules
(`markup::shown`, core's field predicates) instead of copying them; build the
core targets without a sanitizer (`state_seq` runs 22 a second with ASan).

Seen in passing: native shows a host other than the one a link opens
(`ｅｘａｍｐｌｅ.com` shows as `xn--mi7chab1aes7c.com`, the browser opens
`example.com`): UTS 46 mapping before punycode is missing; the web links
`http:///a`, native does not; R2-12-1 confirmed by reading.

## 14 Core: tests

Mutation testing with cargo-mutants on `state.rs` (124 mutants, 49 min) and
`session.rs::check` (73 mutants, 26 min); state measured at 2000 channels,
10 000 conversations, 100 000 members.

| id | sev | how | finding | fix |
|---|---|---|---|---|
| R2-14-1 | Med | run | Same as R2-12-1, reproduced as a hostile test: after 4096 day-long ephemeral messages the session's `Seen` refuses a friend's message as "a second time" (`session.rs:648-658`); no test reaches the bound | Evict as `ephemeral::Seen` does, with a cap per author; test `a_flood_of_ephemeral_messages_does_not_silence_the_others` |
| R2-14-2 | Med | run | `state.rs`: 30 of 124 mutants survive. With every core test passing, `ready` could take in no member and no voice state (`:158`, `:176`), `channel_deleted` could keep only the deleted channel (`:339`), another member's `member` frame could replace `me` (`:303`), and `server`, `members`, `read`, `file_changed` could be dropped whole; `react`'s emoji bound and take-back are untested | One table-driven test: an honest frame of every kind applied to `honest_state()`, asserting what changed; members and voice asserted after `ready` |
| R2-14-3 | Med | run | `damaged.rs` never reaches `session::check` (private): Shelf, Tables, Seen, error quoting, DM ids, pokes, `MAX_CHECKED` get no damaged input in CI. Its `State` is reset by damaged `ready`s and ends at 1 channel and 4 messages, so no bound is approached; `within_bounds` runs about 18 times in 150 000 frames | A `#[doc(hidden)] Checker` used by `Session` and the test; start from a large state; check bounds every 97th frame read |
| R2-14-4 | Low | run | `check`: 9 of 73 mutants survive. Untested: an oversized `voice_state` outside `ready` (`:1111`), the `meta` bound of an `edited` (`:1121`), `MAX_CHECKED` on `reactions` (`:1208`; a 16 MB frame would cost about 10^5 signature checks), and that an honest `channel` or `voice_state` passes | Three frames more in `what_is_kept_by_the_thousand…`; 1001 reactions in `a_page_asks_for_so_many_checks_and_no_more` |
| R2-14-5 | Low | read | 19 of the 47 frames have no hostile test (all have a damaged line); `check` passes them with no rule. Two grow without end in native: `notify` scopes (`native/src/ui.rs:1753`) and the `dm_settings` block list (`:1762`) | Bound `notify.scope` and `blocked` in `check`; one table-driven hostile test for the 19 |
| R2-14-6 | Low | run | R22-3 holds only for its test: a 40-byte `purged` scans every message held, 9 ms at 815 000 messages (`state.rs:500-522`), on native's UI thread; 100 a second keep it 90 % busy. `fixes/07-core-state.md:72` says O(logs + DMs) | A count per author per log; a test at `MAX_LOGS_BYTES` |
| R2-14-7 | Info | run | Every message pays for every log: `settle_back` sums all logs, channels and DMs are scanned as lists; 148 µs into the last DM at 12 000 logs against 21 µs at 100 | A running `total_bytes`; a map from id to index |
| R2-14-8 | Info | read | No test reaches `MAX_MEMBERS` by count, `MAX_SEEN`, `MAX_CHANNELS_SEEN`, `MAX_REMOVED` or the 10 000 former names | Add them |

Measured at that size: `Frame::parse` of a 23.3 MB `ready` 112 ms, `State::new`
51 ms, `State::clone` 210 ms, a history page of 2000 into a full log 20 ms,
`member` 0.2 µs.

Held: all 47 frames have a damaged line; core tests pass (lib 28, damaged 10,
hostile 45); 64 of 73 mutants of `check` are killed; R22-1, -2, -4, -5 hold.

Ideas: a `match` with no wildcard in `every_kind_of_frame_is_read`, so a new
frame without its damaged line does not build; a "large server" fixture built
from `Frame` values; `cargo mutants` on `check` and `state.rs` before a release.

Seen in passing (area 13): `State::apply(Frame::Read)` ignores conversations,
lowers `read_seq` and clears mentions at any seq; a `channel_deleted` naming a
conversation's id removes its log (`state.rs:340`).

## 09 Server: tests and mutation testing

cargo-mutants on `auth.rs`, `budget.rs`, `cases.rs`, `tables.rs`,
`ephemeral.rs`, `limits.rs` in full (432 mutants); `ws.rs` in part (117 of
190 mutants in `Conn::apply`, `eph_piece`, `table_send`, `check_subjects`,
`may_change_ban`, `below`; the round was closed before the rest ran); 38 hand
mutants in `ws.rs`, each removing one budget call or one `active()` check.
Not mutated: `db.rs`, `app.rs`, `files.rs`, `voice.rs`, `media.rs`,
`config.rs`, `web.rs`, `desktop.rs`, the rest of `ws.rs`. A finding marked
run means the mutant passed the whole suite (127 unit, 173 protocol tests).

| id | sev | how | finding | fix |
|---|---|---|---|---|
| R2-09-1 | Med | run | No test tries a role change on an equal or higher member, or a handover by a non-owner: `ws.rs:2200` `\|\|`→`&&` (an admin demotes the owner) and `:2206` (an admin makes someone owner) both pass | Mod on mod, admin on admin and owner, admin giving `owner`: all `forbidden` |
| R2-09-2 | Med | run | A timeout is not shown to hold for ephemeral messages: `active(me)?` removed in `eph_send` (`ws.rs:3281`) and `eph_piece` (`:3424`) passes | `eph` and a piece in `fix14::a_timeout_holds_for_everything_that_takes_part` |
| R2-09-3 | Med | run | The ends of ephemeral transfers are untested: `Relays::stale` → nothing, the idle, lifetime and rate rules, `go_on`, a transfer left with nobody, one recipient leaving ending it for all, `BEHIND`, the clock window. No test sees `eph_end` `stalled` or `behind`; gap 25's 4 kB/s promise is unchecked | Paused-clock unit tests of `Transfer::stale`; two recipients, one leaves; `ts` ± 9 and ± 11 min |
| R2-09-4 | Med | run | 12 budget calls can be removed unseen: `uploads` on `file_begin` (round 1 marked it covered; the refusal seen is the four-ticket cap), `messages` on `edit`, `tables` on join and leave, `profile` on `set_card` and `set_icon`, `cases` on wear and drop, `actions` on the four `sound_*` | Add the frames to `fix14::every_budget_runs_out_…` |
| R2-09-5 | Low | run | Timeout on `case_wear`, `case_drop`, `sound_slots` untested (`ws.rs:1103`, `1123`, `1228`) | The same loop |
| R2-09-6 | Low | run | `limits.rs:266`: reading is never shown to reset the idle clock (a client that only sends could be cut after 10 s); `:101`: the address map could be cleared every 10 s unseen | Two paused-clock tests |
| R2-09-7 | Low | run | Limits inside `apply` with no test at the edge: 100 ACL subjects, topic length and control characters, channel position range, invite code form, `max_uses`/`expires_in`/`max_bans` 0, the timeout boundary | A case each |
| R2-09-8 | Low | run | The `member` frame of a removed member is asserted only for `gone`: dropping `avatar: None`, `card`, `role`, `muted_until`, `online` passes | Assert the whole frame |
| R2-09-9 | Low | run | Invite code letters: `%`→`/` (`auth.rs:31`) leaves 9 letters, about 38 bits, and passes (compare R2-15-5) | 200 codes use all 31 letters |
| R2-09-10 | Low | read | `Client::expect_none` (fix-02, 21 callers, `protocol.rs:10339`) is a 300 ms wait with no fence, as R08-13 was | The actor's fence, then `expect_no` |
| R2-09-11 | Low | run | `table_send`'s take-off of a member who may no longer see the channel (`ws.rs:1762`): `&&`→`\|\|` takes every other player off and passes | Assert who is still seated |
| R2-09-12 | Info | run | Equivalent survivors in `cases.rs`, `limits.rs`, `ephemeral.rs`, `ws.rs:1741` | `#[mutants::skip]` |

Held: `auth.rs` 21 of 22; every `budget.rs` mutant that changes what is
allowed; `tables.rs`; `may_change_ban`, `below`, ban and kick; round 1's hand
mutants; every `ClientMsg` variant and `act` kind appears in `protocol.rs`.

Ideas: a weekly mutants job on the six files (about 4 CPU hours) failing on a
new survivor; budget and timeout checks as one table in `protocol.rs`, with a
test that lists every `ClientMsg` variant; paused-clock tests for every timer.
