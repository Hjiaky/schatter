# Review 06: server HTTP surface and files

A review only: no code was changed. Read against CLAUDE.md and
`docs/ARCHITECTURE.md` → "Clients are not trusted", "Abuse resistance",
"Desktop app download", "Security notes" and Known gaps, and against
`docs/design/files.md` and `files-plan.md`. Line numbers are those of `main` at the time of the
review.

## 1. Scope

- `server/src/web.rs`: router, `/ws` upgrade, `/api/info`, `/api/avatar`, `/api/file`,
  `/f/{hash}/{name}`, `/desktop/…`, `PUT|OPTIONS /api/upload/{ticket}`, the fallback that serves
  static files.
- `server/src/files.rs`: the blob store and the upload tickets.
- `server/src/desktop.rs`: the package scan.
- `server/src/tls.rs`: static, self-signed and ACME TLS.
- `server/src/lib.rs` (`serve`: HTTP/1.1 only, header timeout, acceptor) and
  `server/src/limits.rs` (connection caps, handshake, first-byte and idle timeouts), as far as
  the HTTP surface depends on them.
- What these call into: `media::kind`/`inline`, `ws.rs` `file_begin`/`check_files`/
  `valid_file_name`, `db.rs` `blob`/`channels_of_blob`/`uploaded`/`storage_used`/
  `count_upload`, `app.rs` `key_owner`/`allowed`.

How it was checked: by reading the code, plus a debug build run locally
(`--listen 127.0.0.1:18089`, no web client built) and probed with curl and raw sockets:
path traversal under `/desktop/`, 1 MB and 200-line request headers (431), a request whose
headers never finish (closed after 10 s), unknown paths, `PUT` without `at`, and 5000
pipelined `GET /api/file/<hash>` on one connection (5000 answers in 0.37 s).

## 2. Findings

| ID | Severity | Where | Summary | Known gap |
|----|----------|-------|---------|-----------|
| R06-1 | medium | `ws.rs:1593-1596`, `files.rs:188-192` | The storage quota is the server's, not the member's: one member can fill it for everyone | no |
| R06-2 | medium | `web.rs:45-60`, `web.rs:153-160`, `web.rs:427-435` | Requests without a login cost database and lock time with no budget; keep-alive makes them unlimited per connection | no (next to 5, 8, 12) |
| R06-3 | low | `web.rs:248-345` | A member's downloads have no budget (requests, ranges, bytes) | no |
| R06-4 | low | `files.rs:76-78`, `files.rs:59-72` | Blob files orphaned by a crash are never removed and never counted | no (a `ponytail` in the code) |
| R06-5 | low | `tls.rs:132-150` | ACME renewal fails only into `warn!` lines; when the stream ends, nothing is logged | partly (18 covers `--tls-cert`) |
| R06-6 | low | `web.rs:230-245`, `web.rs:318-320` | The file name in a download URL is whatever the link says, on the server's origin | no |
| R06-7 | low | `files.rs:364-374`, `lib.rs:290-297` | Blocking file and SQLite work under a `std::sync::Mutex` on the async runtime | no |
| R06-8 | info | `web.rs:262-273` | Timing tells "hash in a channel I can't see" from "no such hash" | no (like 14) |
| R06-9 | info | `web.rs:351-375` | The desktop route checks type and size, then opens the path by name (TOCTOU); same-size replacements pass | partly (18) |
| R06-10 | info | `web.rs:328-331` | Private downloads are cacheable in the browser for a year | no |
| R06-11 | info | `web.rs:481-495`, `tls.rs` | `CLIENT_MISSING` has no CSP or nosniff; no HSTS with built-in TLS; unknown `/api/*` and `/f/*` paths return 200 with the app shell | no |
| R06-12 | info | `files.rs:16`, `config.rs:108` | The ticket lifetime (30 min) does not grow with `--max-upload-mb` | no |

### R06-1: the storage quota is the server's, not the member's (medium)

- **Where:** `server/src/ws.rs:1593-1596` (`used` = `SUM(size) FROM blobs`, `quota` =
  `--storage-quota-gb`), `server/src/files.rs:188-192` (`Tickets::open` compares against that
  one number), `server/src/db.rs:527-531`.
- **Rule broken:** "Put whatever is stored, fans out or costs work on a budget in
  `server/src/budget.rs`. Budgets are the member's, shared by their connections and kept
  across reconnects." (CLAUDE.md). Also ARCHITECTURE rule 4: "What is stored … is counted per
  member".
- **Scenario:** with the defaults (`--storage-quota-gb 5`, `--upload-daily-mb 500`,
  `--max-upload-mb 25`), one member with `Attach` in any text channel uploads 500 MB a day of
  random 25 MB files and attaches them, ten files per message (`ws.rs:check_files`). After 10
  days `storage_used` reaches the quota, and every `file_begin` on the server is refused with
  `quota` ("This server has no room for more files."). Nothing is ever deleted
  automatically (`files.md:358`). Several members, or one member with several identities on an
  `--open` server (gap 2), do it faster. Open tickets also count against everyone
  (`pending` is summed over all members, `files.rs:190`), so 4 × 25 MB per member is held
  for up to 30–60 minutes by uploads that are never finished.
- **Known gaps?** No. Gap 15 names a quota overrun by two simultaneous uploads and
  members' pictures, not one member taking all of it.
- **Fix:** a per-member share of storage: `SUM(size)` over blobs that the member's
  `files` rows name (or a stored counter in `users`), checked in `file_begin` beside the
  server total; for example `--storage-member-mb` defaulting to a fraction of the quota.
  Optionally count only the member's own open tickets towards their share.
- **Test:** `protocol.rs`: a server with a small member share; one member uploads and attaches
  until refused (`quota`), and a second member can still begin an upload.

### R06-2: requests without a login cost work and have no budget (medium)

- **Where:** `server/src/web.rs:50` → `avatar` (`web.rs:153-160`, one SQLite query on the
  single locked connection per request); `web.rs:427-435` (`PUT /api/upload/{unknown}` calls
  `Tickets::expire`, a walk over every open ticket under the tickets mutex, with an `unlink`
  for each expired one); `web.rs:262-273` (`/f/…` without a valid key is cheap, with one it
  makes 2+ queries); `lib.rs:342-351` (hyper keep-alive, no per-connection request limit).
- **Rule broken:** "Put whatever is stored, fans out or costs work on a budget." Connection
  limits (`limits.rs`) cap how many connections one address has, not how many requests are
  sent on each.
- **Scenario:** measured locally: 5000 pipelined `GET /api/file/<64 hex>` on **one**
  keep-alive connection were answered in 0.37 s (debug build), that is about 13 000
  database lookups a second through `Db::conn()`, the one connection behind a lock that every
  request, login and history page also waits for (gaps 5 and 12). With the default number of
  connections per address, and with many addresses (gap 9), anyone, member or not, can keep
  the database lock busy. `PUT /api/upload/x?at=0` in a loop does the same to the tickets
  mutex, which every upload piece also takes.
- **Known gaps?** No. Gap 5 is about identities asking for history, gap 8 is about
  connections behind a proxy, gap 12 is about members' turns.
- **Fix:** a per-address token bucket for HTTP requests that reach the database or a lock
  (`avatar`, `download`, unknown-ticket `upload`), keyed like `limits::group`, answering 429;
  or cache `avatars` in memory (it is small, content-addressed and immutable) and stop calling
  `expire` from the anonymous 404 path (the hourly sweep and `file_begin` already call it).
  A cap on requests per keep-alive connection (hyper has none; a counter in a middleware
  that sets `Connection: close`) bounds pipelining.
- **Test:** `protocol.rs`: N+1 rapid `GET /api/file/<hash>` from one address → the last one
  429 (or a hit count on a test hook showing the database was not asked).

### R06-3: a member's downloads have no budget (low)

- **Where:** `server/src/web.rs:248-345` (`download`).
- **Rule broken:** "Put whatever is stored, fans out or costs work on a budget."
- **Scenario:** a member with a key (or anyone who got one: gap 11) requests the same 25 MB
  file in a loop, or thousands of 1-byte `Range` requests per second. Each one is several
  database queries (`channels_of_blob`, then `allowed` → `dm_members` + `acl_subjects` per
  channel, then `blob`) and an open file. Bandwidth and the database lock are unbounded per
  member. Connection limits bound concurrency per address only.
- **Known gaps?** No (gap 11 is about the key leaking, not about its use).
- **Fix:** a `downloads` bucket in `budget.rs`, charged per request in `download` through
  `key_owner`'s member (counted in requests, and optionally bytes per day).
- **Test:** `protocol.rs`: one key, many requests in a row → 429 after the bucket is empty,
  a different member unaffected.

### R06-4: blob files orphaned by a crash stay forever (low)

- **Where:** `server/src/files.rs:76-78` (the `ponytail` comment says so), `files.rs:59-72`
  (`keep` renames before `finish_upload` commits, `files.rs:369-374`), `lib.rs:294-295`
  (unlink after the commit).
- **Rule broken:** "Give everything an end: … anything a member can add to."
- **Scenario:** the process stops (crash, OOM, `kill -9`, power) between `keep` and
  `finish_upload`, or between `drop_stale_uploads` committing and `Store::remove`. The file
  stays under `files/xx/`, no blob row names it, `storage_used` does not count it, and no
  sweep ever removes it. A member cannot cause the crash, so it grows only with restarts, but
  disk use can drift away from the quota for good. (`keep` reuses such a file if the same bytes
  arrive again: harmless, since the name is the hash of a complete rename.)
- **Known gaps?** No; only the code comment.
- **Fix:** the sweep the comment proposes, at start in `Store::open`: list `files/??/*`,
  remove the names that have no `blobs` row (under `lock`).
- **Test:** unit test in `files.rs`: a file under `files/ab/` with no row is gone after
  `Store::open` + sweep; one with a row stays.

### R06-5: ACME renewal failure is a log line; the end of the stream is silent (low)

- **Where:** `server/src/tls.rs:132-150`.
- **Rule broken:** none of the client rules; it is an operations failure mode the review
  was asked to check. The comment in the code says: "If this loop ends, the certificate is
  never renewed again and runs out weeks later with nobody having been told."
- **Scenario:** (a) `state.next()` returns `None` → `break` with no log at all
  (`tls.rs:143`), and renewal stops. (b) Renewals that keep failing (DNS moved, port 443 not
  reachable for TLS-ALPN-01, Let's Encrypt rate limit after the `acme/` cache was lost) only
  produce `warn!("certificate: …")` lines; nothing grows louder as expiry nears, nothing in
  `/api/info` or for the owner in the client shows it, and when the certificate expires
  every browser refuses the server.
- **Known gaps?** Partly: gap 18 says a `--tls-cert` certificate is read once; the ACME
  failure mode is not listed.
- **Fix:** `error!` on `Ok(None)`. Keep the certificate's `not_after` (from the resolver or
  the cache), and log at `error` once a day from 14 days before expiry if no renewal
  succeeded; optionally tell the owner in `ready`.
- **Test:** hard to test end to end; a unit test of the "days left → level" decision.

### R06-6: the file name in a download URL is the link maker's (low)

- **Where:** `server/src/web.rs:230-245` (`content_disposition` from the URL's `{name}`),
  `web.rs:318-320`.
- **Rule broken:** "Do not pass on what would mislead or break an honest client." (by
  design, `files.md` says `{name}` "only decorates").
- **Scenario:** a member uploads a PNG/HTML polyglot, or any opaque blob, and hands someone
  `https://server/f/<hash>/Invoice.html?k=<their own key>` (or `…/setup.exe`). The server's
  trusted origin serves it with `Content-Disposition: …; filename*=UTF-8''Invoice.html`. In
  the browser it is safe (a picture is `inline` with `nosniff` and `sandbox`; anything else is
  `attachment` and `application/octet-stream`), but the saved file takes the chosen extension,
  and opening it locally runs it as HTML from `file://`, or as a program. The stored name of the
  attachment (`files.name`) is not consulted.
- **Known gaps?** No.
- **Fix:** take the name from the `files` row (the newest one in a channel the member may
  view, for that hash) and ignore the path segment, or refuse when they differ; at least
  never give an extension that does not fit the sniffed type for `inline` types.
- **Test:** `protocol.rs`: a PNG uploaded as `p.png` and fetched as `/f/<h>/x.html` →
  `filename*` is `p.png` (or 404).

### R06-7: blocking work under a std mutex on the async runtime (low)

- **Where:** `server/src/files.rs:368-374` (`Store::keep`: `exists`, `set_permissions`,
  `create_dir_all`, `rename`, then a SQLite transaction, all while holding
  `store.lock`, in an async task); `files.rs:79-97` (`Store::remove`, a query and an `unlink`
  per hash under the same lock) called from the hourly task `lib.rs:290-297` and from
  delete/ban paths.
- **Rule broken:** none directly ("A failure ends the request, never the process" holds).
  It costs latency: a slow disk or a busy database lock stalls a runtime worker, and the
  hourly sweep of many hashes blocks every finishing upload.
- **Fix:** run the `keep` + `finish_upload` step inside the existing `spawn_blocking`, or a
  second one; the same for `Store::remove`.
- **Test:** none needed beyond the existing ones.

### R06-8: timing separates "hidden" from "absent" for a known hash (info)

- **Where:** `server/src/web.rs:262-273`.
- **Rule:** "refuse what someone may not see like what is not there." The bodies and headers
  are identical (`not_found()`), which is upheld. Timing is not: for a hash with no `files`
  row, `channels_of_blob` returns nothing and `allowed` is never called; for a hash in a
  hidden channel, `allowed` runs 2–3 more queries per channel.
- **Scenario:** only someone who already knows a hash (has the bytes, or saw it before losing
  access) can ask, and learns whether that file is still attached somewhere. That is the
  same class as gap 14 (message ids).
- **Known gaps?** No, but it fits next to 14.
- **Fix:** accept it and name it in gap 14, or always run the same number of queries.
- **Test:** none (timing).

### R06-9: desktop route: TOCTOU and same-size replacements (info)

- **Where:** `server/src/web.rs:351-375`.
- **Scenario:** `symlink_metadata` checks "regular file of the scanned size", then
  `File::open(&path)` opens the name again and follows a symlink placed in between. A file
  replaced by another of the same size is served under the hash the scan computed. Both
  require write access to `{data_dir}/desktop`, i.e. the operator or someone who already owns
  the server. The app checks the SHA-256 itself (ARCHITECTURE "Desktop app download"), so it
  refuses the result. A browser user who downloads by hand does not.
- **Known gaps?** Partly: gap 18 (the hash comes from the same server).
- **Fix:** open first (`O_NOFOLLOW` via `custom_flags` on Unix), then `metadata()` on the
  handle; optionally keep the open handle from the scan.
- **Test:** existing `desktop_download_refuses_a_replaced_file` covers a size change; a
  same-size swap is untested.

### R06-10: private downloads cacheable for a year (info)

- **Where:** `server/src/web.rs:328-331`: `Cache-Control: private, max-age=31536000,
  immutable`.
- **Scenario:** correct for shared caches (`private`). The browser keeps the bytes, under a URL
  that holds the member's key, for a year, after access is revoked and after the key
  changes. On a shared computer the disk cache has the file. The content is immutable, so this
  is a trade-off, not a bug.
- **Fix (optional):** `private, max-age=<key lifetime>` or `no-store` for non-inline types.

### R06-11: small header gaps (info)

- `server/src/web.rs:481-495`: when the binary has no web client, the HTML page
  `CLIENT_MISSING` is sent without `Content-Security-Policy`, `X-Content-Type-Options` or
  `Referrer-Policy` (seen locally). It is static text, so there is nothing to exploit.
- No `Strict-Transport-Security` with built-in TLS (`tls.rs`, `web.rs`). The server does not
  listen on port 80, so the missing redirect matters less, but a first visit typed as `http://`
  to a host whose port 443 is this server is not upgraded.
- The fallback (`web.rs:481-495`) returns 200 with the app shell for every unknown path,
  including `/api/nothing` and `/f/abc` (seen locally). That is harmless, but a client that
  probes the API cannot tell "route missing" from "route present".

### R06-12: ticket lifetime is fixed while the file size is not (info)

- **Where:** `server/src/files.rs:16` (30 min from `file_begin`), `config.rs:108`
  (`--max-upload-mb`, no upper bound).
- **Scenario:** an operator who sets `--max-upload-mb 2000` makes uploads that need
  about 1.1 MB/s sustained; slower members fail at 30 min, and their day is already counted
  (`ws.rs:1611-1620`). This is an operations issue, not a security one.
- **Fix:** derive the lifetime from the size (with a floor and a ceiling), or warn in
  `cfg.warnings()`.

## 3. Route inventory

| Method | Path | Auth | Limits / headers |
|--------|------|------|------------------|
| GET | `/ws` | signed handshake after upgrade; no Origin check (no ambient credentials) | per-address admission behind `--trust-proxy` (`web.rs:83-125`), frame ≤ `MAX_FRAME_LEN`, 8 kB buffers |
| GET | `/api/info` | none | ACAO `*`; served from memory, no DB |
| GET | `/api/avatar/{hash}`, `/api/file/{hash}` | none (capability: hash of content) | 64 hex or 404; one DB query (R06-2); CSP `default-src 'none'; sandbox`, nosniff, `public, immutable`, ACAO `*`, CORP cross-origin |
| GET (HEAD) | `/f/{hash}/{name}?k=` | member file key → `key_owner` (in memory, DB `user`) → `Perm::View` on a live channel with that hash/thumb, decided from the DB per request | 404 for every refusal; one `bytes=` range; streamed 64 KiB; CSP sandbox, nosniff, `Content-Disposition` from server-sniffed type, `Referrer-Policy: no-referrer`, `private, immutable`; no budget (R06-3) |
| GET | `/desktop/`, `/desktop/{*file}` | none | only names the start-up scan listed; type and size rechecked; `attachment`, `octet-stream`, nosniff |
| PUT | `/api/upload/{ticket}?at=` | ticket (128 bit, from `file_begin`, which checks uploads on, budget, view+send, not DM, `Attach`, not timed out, size, quota, 4 tickets, day) | ticket looked up before the body; one piece in flight per ticket (409); body ≤ `UPLOAD_CHUNK` via `to_bytes` while streaming (413); 120 s per piece (408); offset (409 + `at`); hash at the end (422) |
| OPTIONS | `/api/upload/{ticket}` | none | CORS preflight, PUT only |
| GET | anything else | none | embedded assets or `index.html`; CSP, nosniff, no-referrer; `assets/` immutable |

All routes: HTTP/1.1 only (`lib.rs:344`), request headers within 10 s (`lib.rs:351`, confirmed:
closed at 10.0 s), header block limited by hyper (1 MB and 200 lines → 431, confirmed), TLS
handshake 10 s, first byte 10 s, 60 s idle in both directions (`limits.rs`), connections capped
in total and per address/64 before anything is read.

## 4. Missing tests

- Per-member storage share (R06-1): none exists, because the rule does not exist.
- A rate limit on anonymous HTTP (`/api/file`, unknown tickets) and on downloads (R06-2, R06-3).
- A crash orphan under `files/` being swept (R06-4).
- `/f/<h>/<other name>` giving the stored name, or refusing (R06-6).
- A same-size replacement, or a symlink swapped in, under `/desktop/` after the scan (R06-9).
- A piece that trickles past `PIECE_WITHIN` → 408 and the ticket still usable (the 408 path at
  `web.rs:443` is not exercised in `protocol.rs`; `a_ticket_is_good_for_one_piece_at_a_time`
  covers the claim, not the timeout).
- Header read timeout and 431 for oversized headers at the server level (confirmed by hand
  here, not in `protocol.rs`).
- A ticket of a member whose `Attach` is removed mid-upload: the upload finishes, the attach
  is refused (behaviour is right by reading; untested).

## 5. Checked and upheld

- **Path traversal:** blob paths come from `is_hex(…, 64)`-checked hashes only
  (`web.rs:154`, `web.rs:259`, `ws.rs:1573`); `Store::path` tolerates short hashes
  (`files.rs:47-51`); ticket names are server-generated and must exist in the map before
  `tmp()` is touched; `/desktop/` serves only names from the scan (confirmed: `..%2F` and
  `../` → 404); embedded assets cannot reach the disk.
- **Size caps while streaming:** `axum::body::to_bytes(body, UPLOAD_CHUNK)` stops at the
  limit; the ticket is checked before the body is read (`web.rs:427-441`); one piece in memory
  per ticket; four tickets per member; `size` 1..=max at `file_begin`; a piece past `size` drops
  the upload.
- **Content type:** decided on the server from the first 64 bytes (`media::kind`); only
  PNG/JPEG/GIF/WebP/AVIF/MP4/WebM and listed sounds are `inline`; HTML, SVG, XML, PDF and
  everything else are `application/octet-stream` + `attachment`. Every blob and avatar
  response has `CSP: default-src 'none'; sandbox` and `nosniff`, so a polyglot cannot run
  script in the server's origin.
- **Content-Disposition:** `filename*=` with every byte outside the unreserved set escaped;
  invalid names give no file name (unit test `ranges_and_names`).
- **Range:** one range only; suffix, open and clamped ends; no underflow (`checked_sub`);
  anything else → whole file; the body is streamed and bounded by `len`.
- **Authority on download:** decided per request from the database (`key_owner` reloads the
  member; `allowed` reads `dm_members`/`acl_subjects`); deleted channels never authorise
  (`channels_of_blob` joins `channels`); keys dropped on kick/ban/leave and 10 min after the last
  session.
- **Attach needs one's own upload:** `check_files` requires an `uploads` row of the sender for
  every `h` and `t` (`ws.rs:3167-3179`), so knowing a hash does not let someone pull a hidden
  file into a channel they can see.
- **Hidden vs absent:** one `not_found()` for every refusal on `/f/` and `/desktop/` (except
  timing, R06-8).
- **Aborted uploads:** tmp files removed on mismatch, cancel, disconnect, kick/ban, expiry, I/O
  error, dropped piece task; `tmp/` emptied at start; a piece survives its client going away
  (`tokio::spawn`).
- **Quota race between two `file_begin`:** open tickets count (`files.rs:190`) and the check is
  under the mutex.
- **Daily budget:** counted at `file_begin` after the ticket, so a refused fifth ticket does not
  use the day.
- **Slowloris:** headers 10 s, handshake 10 s, first byte 10 s, idle 60 s read and write, piece
  120 s; HTTP/2 off.
- **TLS:** 1.3 only on our handshakes; ALPN `http/1.1`; self-signed and key files 0600 (and
  umask 077); ACME renewal loop survives panics.
- **Desktop packages:** strict name pattern and numeric version; symlinks and directories
  skipped at the scan; served as `attachment`/`octet-stream`/nosniff; SHA-256 and size
  published in `/api/info`.
- **Download key in URL:** `Referrer-Policy: no-referrer` on downloads and the app shell (the
  rest is gap 11).

## 6. Open questions

1. Is a server-wide quota with no member share a deliberate choice (small, trusted servers)?
   If so, it should be listed under Known gaps (R06-1).
2. Should anonymous HTTP be held to an address budget like connections are, or is the
   connection cap meant to be enough? If the latter, gap 5/12 should say that requests without
   a login also take the database lock (R06-2).
3. Does Chrome's or Firefox's built-in PDF viewer ever get a stored blob? (`%PDF` is
   octet-stream + attachment today, so no; only relevant if PDF is ever made `inline`, which
   under `sandbox` behaves differently in each browser.)
4. Should `/f/` without a valid key answer exactly like a hidden file in time too, or is
   timing out of scope for "refusals say little" (R06-8)?
