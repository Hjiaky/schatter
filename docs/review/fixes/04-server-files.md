# Fixes 04: server files, HTTP details, TLS, small server items

Branch `claude/fix-04-server-files`. Findings from `06-server-http.md`,
`21-fuzz-server.md`, `13-native-media.md` (R13-1, server half) and
`verify-01-soundboard.md`.

Commits:

- `a6ce744` server: sweep blob files a crash orphaned; file work off the runtime
- `61c20b3` server: ACME renewal that keeps failing, or stops, is an error
- `b60b43c` server: HTTP details, desktop route, frame errors, MP4 sounds

New tests sit in blocks marked `// fix-04` (end of `server/tests/protocol.rs`,
end of the test modules of `files.rs`, `media.rs`, `tls.rs`). Each was
checked by putting its fix back the way it was, alone: every one of the 12
mutants below made its test fail, and every test passes with the fix.

| Mutant (fix undone) | Test that fails |
|---|---|
| serde's text in the malformed-frame error | `a_malformed_frame_is_answered_without_its_text` |
| no MP4 check in `check_sound_file` | `a_sound_that_asks_a_decoder_for_too_much_is_refused` |
| download name from the address | `a_download_is_named_as_it_was_attached` |
| `max-age=31536000, immutable` | `a_download_is_named_as_it_was_attached` |
| app shell for `/api/*`, `/f/*` | `unknown_api_paths_are_not_found_and_pages_carry_a_policy` |
| no nosniff / referrer policy on the no-client page | `unknown_api_paths_are_not_found_and_pages_carry_a_policy` |
| no HSTS layer | `a_certificate_of_its_own_brings_strict_transport_security` |
| HSTS with a self-signed certificate too | `a_certificate_of_its_own_brings_strict_transport_security` |
| desktop route checks the size only | `desktop_download_refuses_a_same_size_replacement` |
| no sweep at start | `files_no_upload_names_are_swept_at_start` |
| `block_in_place` removed | `files::tests::a_finishing_upload_that_waits_holds_up_no_other_task` |
| renewal failures never louder | `tls::tests::renewal_failures_grow_louder_after_a_day` |

## Findings

### R06-4: blob files orphaned by a crash. **Fixed** (`a6ce744`)

`Store::sweep` runs once at start, before anything is served. It lists
`files/xx/*` and removes every regular file whose name is 64 hex digits in
the directory of its first two that has no `blobs` row. It holds the store's
lock while it does so. Other names are not the store's and are left alone.
It logs at warn how many files it removed and how many bytes they held. A
database error stops the sweep and keeps every file.

Tests: `files::tests::the_sweep_takes_only_files_no_blob_names` (named file
stays, orphan goes, misplaced and foreign names stay, the count is right),
`protocol.rs::files_no_upload_names_are_swept_at_start` (a real restart).

### R06-5: ACME renewal failures. **Fixed in part** (`61c20b3`)

- The stream ending (`Ok(None)`) is logged at **error**, with "renewal has
  stopped and will not run again; restart the server". rustls-acme 0.15.4
  never actually ends the stream (`poll_next` wraps `poll_next_infinite`), so
  the loop still breaks there: polling a finished stream again is not
  defined.
- Failed renewals (errors and caught panics) are logged at warn at first.
  Once renewals have failed for 24 h without a success, they are logged at
  **error**, every time. Any success resets this (`loudness`).
- **Left open:** the server does not track the certificate's `not_after`.
  rustls-acme keeps it private, and reading it ourselves would need
  `x509-parser` as a direct dependency. That would change `Cargo.lock`
  under 13 parallel sessions. The owner is also not told in the client.
  Proposed Known-gaps wording, to add to gap 18: "With `--domain`, a renewal
  that keeps failing is only in the server's log (as an error once it has
  failed for a day); nothing tells the owner in the client, and the server
  does not say how long the certificate has left."

Test: `tls::tests::renewal_failures_grow_louder_after_a_day` (the
days-to-level decision). The loop itself is not tested end to end.

### R06-6: the download name comes from the link. **Fixed** (`b60b43c`)

`/f/{hash}/{name}` ignores `{name}`. `Content-Disposition` now carries the
name of the newest attachment of that hash in a channel the member may view
(`db::attachments_of_blob`, newest first, then filtered by `allowed`). A
thumbnail has no name of its own, so it is served with no file name. The
same query now decides access, replacing `channels_of_blob` in `download`.
`channels_of_blob` keeps its unit test and has no other caller; it is left
in place to avoid conflicts with other sessions.

**Left open:** the stored name is still whatever the member who attached
the file chose. A PNG attached as `x.html` is saved as `x.html`, but that is
the name every honest client already shows for the attachment, so the saved
file matches what the user saw. Proposed Known-gaps wording: "A download is
saved under the name it was attached as, which its uploader chose: an
extension that does not fit the file's type is not corrected."

Tests: `a_download_is_named_as_it_was_attached` (`/f/<h>/Invoice.html` gives
`p.png`, never the name of the same bytes in a channel the member cannot
see). `files_are_served_to_those_who_may_see_them` was changed: its
header-injection-through-the-URL cases now check that the URL name never
reaches the header. How a name is escaped is still covered by the unit test
`web::tests::ranges_and_names`.

### R06-7: blocking work on the async runtime. **Fixed** (`a6ce744`)

Two pieces of work now run through `files::off_the_runtime`:
`keep` + `finish_upload` (under the store's lock) and `Store::remove`. On a
multi-thread runtime that is `tokio::task::block_in_place`; elsewhere (one
thread, no runtime, a thread of the blocking pool) the work runs as it is.
The brief allowed "spawn_blocking or equivalent". `block_in_place` keeps
`remove` synchronous for its callers in `ws.rs`, so the existing tests that
check the disk right after a delete still hold. `Db` is not `'static`, so
`spawn_blocking` would have meant changing the signatures across `ws.rs`.
Every other database query still runs on the runtime (the `db.rs`
"ponytail", gap 12); that is outside this finding.

Test: `files::tests::a_finishing_upload_that_waits_holds_up_no_other_task`.
On a runtime with one worker, an upload's last piece waits 1.5 s on the
store's lock while another task's 100 ms timer still finishes in under
900 ms.

### R06-9: desktop route TOCTOU and same-size replacements. **Fixed** (`b60b43c`)

The scan now opens each package with `O_NOFOLLOW` (on Unix) and records a
`Stamp`: size, modification time, and device and inode (on Unix). The
package is listed only if the file did not change while it was hashed. The
route opens once (`O_NOFOLLOW`, on the blocking pool), runs every check on
the open handle (`metadata()`, regular file, same `Stamp`), and streams from
that handle. A link swapped in, another file renamed over the name, and
bytes written over the file are all a 404. On Windows there is no inode, so
size and modification time are what is compared.

Test: `desktop_download_refuses_a_same_size_replacement` (a rename of a
same-size file, and a same-size write in place).

### R06-10: private downloads cacheable for a year. **Fixed** (`b60b43c`)

`Cache-Control: private, max-age=600` (`web::DOWNLOAD_CACHE`). That is the
key's lifetime after its last session. `immutable` is gone.

Test: `a_download_is_named_as_it_was_attached`, plus the changed header
list in `files_are_served_to_those_who_may_see_them`.

### R06-11: small header gaps. **Fixed** (`b60b43c`)

- `/api`, `/api/…`, `/f` and `/f/…` that match no route answer the same bare
  404 as every other refusal (with `Access-Control-Allow-Origin: *`).
  `/apis` and `/fun` still get the app shell.
- The no-client page (`client_missing`) carries `Content-Security-Policy:
  default-src 'none'; style-src 'unsafe-inline'; base-uri 'none';
  form-action 'none'; frame-ancestors 'none'`, `nosniff`, `no-referrer` and
  `no-cache`.
- `Strict-Transport-Security: max-age=31536000` is on every answer when the
  server holds a certificate browsers trust (`--tls-cert`/`--tls-key` or
  `--domain`). It is not sent with `--tls-self-signed`, where browsers
  ignore it, and not on plain HTTP. `includeSubDomains` is left out because
  subdomains may belong to anyone.

Tests: `unknown_api_paths_are_not_found_and_pages_carry_a_policy`,
`a_certificate_of_its_own_brings_strict_transport_security`.

### R21-1: malformed-frame errors echo client text. **Fixed** (`b60b43c`)

`ws::malformed`: `Malformed message: <unreadable | not JSON | not a frame of
this protocol | cut short> (line L, column C).` The code is still
`bad_request`. serde's description is no longer sent, so unknown kinds,
strings of the wrong type and direction marks never come back. As a
side effect, a third-party developer no longer sees which field was
missing; that is the cost of echoing nothing.

Test: `a_malformed_frame_is_answered_without_its_text` (an unknown kind with
U+202E, a string where a number belongs, a list where a string belongs,
and text that is not JSON).

### R21-2: `voice_sdp` with nothing pending, `screen_watch` of nobody. **Not a code change**

The report's own suggestion is that the server is right (rule 5) and the
protocol document should say these get no reply. The code sits in
`voice.rs` and the `ScreenWatch` handler, which belong to fix-03, so no code
was changed here. The wording is under "Doc changes needed".

### R13-1 (server half): soundboard MP4 that aborts the native client. **Fixed as defence in depth** (`b60b43c`)

`sound_add` (`check_sound_file`) now looks inside a file sniffed as
`audio/mp4` (`media::mp4_sound_fits`). It walks every top-level `moov`,
every `trak/mdia/minf/stbl/stsd` inside it, and every sample entry in each.
It refuses:

- boxes that do not fit (a size below its header, past what holds them,
  cut short). Size 0 (to the end) and 64-bit sizes are understood.
- a version-2 sample entry too short to state its frames per packet, or
  one that states more than `MAX_FRAMES_PER_PACKET` = 2^18. That is V1's
  number: 2^18 × 26 channels × 8 bytes is 52 MiB.

The check reads every sample entry whose version field is 2, not only
`lpcm`. Symphonia trusts the field for every PCM type. A non-audio entry
whose bytes at that place happen to read 2 (for example `tx3g` flags) may
be refused; the most conservative reading of "refuse what a client cannot
safely decode" was chosen. `sound_update` changes no file, so it needs no
check. The refusal uses the existing `bad_request` and message. The
verifier's ignored test `a_sound_that_asks_for_64_gib_reaches_a_member`
became `a_sound_that_asks_a_decoder_for_too_much_is_refused`, which asserts
the refusal. Its two MP4s were copied to `server/tests/fixtures/`.

**Left open:**

- Sounds already stored are not checked again: a board that already holds
  such a file keeps serving it.
- Only MP4 is looked into. WAV, FLAC, Ogg, MP3 and WebM/Matroska are still
  taken on their first bytes.
- Attachments (`/f/`) are not checked; native does not play them through
  `sounds::decode`.
- A hostile server skips all of this. The real fix is fix-09's, in
  `native/src/sounds.rs`.

Proposed Known-gaps wording: "The server looks into an MP4 sound of the
soundboard (its boxes, and how many frames a packet its tracks claim), but
takes every other sound format on its first bytes, and does not check
sounds stored before it learned to; what a client decodes it must still
hold to its own limits."

Tests: `a_sound_that_asks_a_decoder_for_too_much_is_refused` (the
verifier's 2^32 − 1 file refused, a cut copy refused, the 1-frame control
taken and listed to a member), and
`media::tests::an_mp4_sound_may_ask_for_so_many_frames_a_packet_and_no_more`
(2^18 taken, 2^18 + 1 refused, short v2 entry refused, v0 entry taken,
size-0 and 64-bit boxes taken, bad box sizes refused).

## Protocol changes other implementations can see

All of these are backwards compatible: no frame, field or code changes.

- `error` for a malformed frame: same code `bad_request`, new message text
  (no echo). No client in this repository parses that message.
- `sound_add`: an MP4 described above is refused with the existing
  `bad_request`. An honest client never sends one. An older client sees the
  same error it would get for any file that is not a sound.
- `GET /f/{hash}/{name}`: the `filename*` given is the stored one, and the
  cache lifetime is 600 s. Clients build the URL from the attachment's
  name, so honest clients see no difference.
- Unknown `/api/*` and `/f/*` give 404 instead of the app shell, and HSTS
  is sent with a trusted certificate. An older client fetches only
  existing routes.

## Check results

- `cargo fmt --all`: clean.
- `cargo clippy --workspace --all-targets`: no warnings.
- `cargo test --workspace`: all pass (server lib 97, protocol 116, rtc 2,
  and the rest).
- `pnpm --dir client build`, then `cargo build`: ok. The client is
  unchanged, so `pnpm --dir client check` and `test` were not run.
- `node e2e/smoke.mjs`: **fails** at "a channel restricted to a group
  disappears for everyone else": the next step waits 30 s for
  `getByTestId('member-…')`. `node e2e/older.mjs`: **fails** at "a message
  offers no reply, …", waiting for `member-…` the same way. Both fail
  identically on the unchanged tree (the changes stashed, the server
  rebuilt), so they predate this branch and are not caused by it. Not
  chased.
- Native checks: not run. Nothing under `native/`, `core/` or `proto/`
  changed.

## Doc changes needed

1. `docs/design/files.md` §5, the paragraph "If the server dies between
   commit and unlink, a file stays on disk without a row." and the
   `ponytail` comment under it. Replace both with:
   "If the server dies between commit and unlink, or between keeping a
   finished upload and recording its blob, a file stays on disk without a
   row. The server removes such files when it next starts, and logs how
   many there were and how many bytes they held."
   Also in §5: "by an hourly task (none exists yet)". The task exists
   (`lib.rs`), so this should read "by an hourly task".

2. `docs/design/files.md` §7.1, "`name` is for the browser's save dialog
   and is not looked at." Replace with:
   "`name` is not looked at. The save dialog gets the name of the newest
   attachment of this hash in a channel the member may view (none for a
   thumbnail), so a link cannot rename a file."

3. `docs/design/files.md` §7.2, the `Cache-Control` row: `private,
   max-age=600`. Add under the table: "Ten minutes is as long as a key
   lives after its member's last session; a browser on a shared computer
   does not keep the file for longer."

4. `docs/ARCHITECTURE.md` → "Desktop app download", after "any other name
   is a bare 404, so nothing outside the directory is ever opened.", add:
   "The file is opened once, without following a link, and served only if
   the open file is still the one the scan hashed (same size, modification
   time and inode); a file replaced or written over since is a 404 too."

5. `docs/ARCHITECTURE.md` → "Clients are not trusted", rule 8. After "An
   error quotes at most a few hundred bytes of what was sent", add: ";
   one about a frame that is not JSON, or not a frame of the protocol,
   quotes none of it and says only what kind of wrong and where".

6. `docs/ARCHITECTURE.md` → "Abuse resistance", the bullet "What keeps
   running.", append: "A certificate renewal that has failed for a day,
   or a renewal loop that has ended, is logged as an error."

7. `docs/ARCHITECTURE.md` → "Security notes", first bullet, append: "With
   a certificate of its own (`--tls-cert` or `--domain`) every answer
   carries `Strict-Transport-Security: max-age=31536000` (not for
   subdomains, not with a self-signed certificate). Addresses under
   `/api/` and `/f/` that are no route answer 404, not the app."

8. `docs/ARCHITECTURE.md` → "Abuse resistance", the bullet about the
   soundboard ("A timeout also covers the soundboard …") or wherever
   `sound_add` is described. Add: "A sound is taken on its first bytes,
   and an MP4 is looked into as well: one whose boxes do not fit, or
   whose sample entry claims more than 2^18 frames a packet (what a
   decoder makes room for before it reads), is refused."

9. `docs/ARCHITECTURE.md` → "Voice" (Protocol v1), after the sentence
   about `voice_offer` / `voice_sdp` (R21-2): "A `voice_sdp` that answers
   no offer the server is waiting on, and a `screen_watch` of someone
   who shares nothing, change nothing and get no reply (rule 5); a client
   must not wait for one." The same could go in "Screen sharing" →
   "Opt-in".

10. Known gaps: add the wordings proposed above under R06-5 (into 18),
    R06-6 and R13-1.
