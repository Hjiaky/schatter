# Files and the File Browser Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Members attach files to messages in text channels; moderators and admins manage all of a channel's files in a tree browser.

**Architecture:** Every file is an attachment of a signed chat message. Bytes live content-addressed under `{data_dir}/files/`, a `files` table holds each attachment's current folder and name. Upload is `file_begin` over the WebSocket, then pieces by HTTP `PUT` against a one-time ticket; download is `GET /f/{hash}/{name}?k=` with a per-member key and a view check.

**Tech Stack:** Rust (axum 0.8, rusqlite, tokio, sha2), Svelte 5 + TypeScript, WebCrypto, Playwright smoke test. No new dependency.

**Spec:** [files.md](files.md). Section numbers below (§) refer to it. Read it first.

## Global Constraints

- No files in direct messages: refused by the server with code `no_files_in_dm`, no paperclip in the client.
- Limits (defaults): one file 25 MB (`--max-upload-mb`), all files 5 GB (`--storage-quota-gb`), 500 MB per member per UTC day (`--upload-daily-mb`), `--no-uploads`. Each also as `SCHATTER_…` variable. Piece size 512 KiB. 10 files per message. Thumbnail at most 64 KB. Ticket lives 30 minutes, at most 4 open per member. File key dies 10 minutes after the member's last connection.
- Every file response carries all headers of §7.2. Refusals of a download are 404.
- The server reads only the first bytes of a file (type detection in `media.rs`), never decodes it.
- No new dependency in `server/Cargo.toml` or `client/package.json`.
- Rejections use `Reject::new(code, message)` with a sentence a person can read.
- Comments say why, in plain English. A deliberate shortcut with a known ceiling gets a `ponytail:` comment naming the ceiling and the upgrade path (the spec marks three).
- After each task: `cargo fmt`, `cargo clippy --all-targets` clean, `cargo test -p schatter-server` green, and for client tasks `pnpm --dir client check` with 0 errors and 0 warnings.
- Never print a line containing `claim=` from server output.
- Commit after each task. Do not push, do not deploy.

## Review Focus

1. **An upload interrupted mid-piece** (network drop, tab in background): the client asks again, gets `409 {"at": n}`, and continues from `n`; the file arrives intact. Test in Task 2.
2. **The same bytes uploaded by two members at once, or attached twice in one message:** both uploads succeed, one blob on disk, deleting one message keeps the file for the other. Tests in Tasks 2 and 5.
3. **File names with quotes, line breaks, non-ASCII, 255 bytes:** `Content-Disposition` is well-formed (`filename*=UTF-8''…` percent-encoded), no header can be injected, the name survives a download. Test in Task 4.
4. **Two uploads begun together that each fit the quota but not both:** the second `file_begin` is refused, because open tickets count toward the quota. Test in Task 2.
5. **A member loses `view` on the channel, or is kicked, with links in hand:** the next request is 404 at once. Test in Task 4.

## File structure

| File | Responsibility |
|---|---|
| `server/src/files.rs` (new) | The blob store on disk and the upload tickets in memory. |
| `server/src/db.rs` | Migration 10 and every query on `blobs`, `uploads`, `files`. |
| `server/src/proto.rs` | New frames, actions, `FileRef`, `FileEntry`, runtime `Limits`. |
| `server/src/ws.rs` | `file_begin`, `files` in `check_meta` and `send`, edit/delete paths, `files_list`, the two actions. |
| `server/src/web.rs` | `PUT /api/upload/{ticket}`, `GET /f/{hash}/{name}`. |
| `server/src/app.rs` | `Perm::Attach`, file keys, `file_changed` fan-out, hourly sweep. |
| `server/src/media.rs` | `kind(data) -> (&'static str, bool)` for the allow-list of §7.2. |
| `server/src/limits.rs` | Idle timer also reset by bytes written. |
| `client/src/lib/files.ts` (new) | Pure helpers: hash, metadata stripping, thumbnail, name and folder rules. |
| `client/scripts/files.check.mjs` (new) | Check of the pure helpers. |
| `client/src/lib/server.svelte.ts` | Upload, sending with files, file URLs, verification, browser state. |
| `client/src/components/Attachments.svelte` (new) | Files of one message in chat. |
| `client/src/components/FileBrowser.svelte` (new) | The browser dialog. |
| `client/src/components/Chat.svelte` | Paperclip, paste, drop, chips. |

---

# Stage 1: files in chat

### Task 1: Store and schema

**Files:** Create `server/src/files.rs`. Modify `server/src/db.rs`, `server/src/config.rs`, `server/src/lib.rs`, `server/src/app.rs`, `server/src/media.rs`.

**Produces:**

```rust
// files.rs
pub struct Store { /* root: {data_dir}/files */ }
impl Store {
    pub fn open(data_dir: &Path) -> io::Result<Store>;      // creates files/ and files/tmp/, empties tmp/
    pub fn path(&self, hash: &str) -> PathBuf;              // files/ab/abcdef…
    pub fn tmp(&self, ticket: &str) -> PathBuf;
    pub fn keep(&self, ticket: &str, hash: &str) -> io::Result<()>;  // rename into place, mode 0600; drops tmp if the blob exists
    pub fn remove(&self, hashes: &[String]);                // unlink, errors logged
}
// db.rs (methods on Db unless marked tx)
pub struct FileRow<'a> { pub id: &'a str, pub channel: &'a str, pub folder: &'a str, pub name: &'a str,
                         pub hash: &'a str, pub thumb: Option<&'a str>, pub size: i64,
                         pub uploader: &'a str, pub ts: i64, pub msg: &'a str }
pub fn storage_used(&self) -> Result<i64>;                                  // SUM(blobs.size)
pub fn count_upload(&self, user: &str, day: i64, bytes: i64, max: i64) -> Result<bool>; // false: over the day
pub fn finish_upload(&self, hash: &str, size: i64, mime: &str, user: &str, ts: i64) -> Result<()>;
pub fn uploaded(&self, user: &str, hash: &str) -> Result<Option<(i64, String)>>;        // size, mime
pub fn blob(&self, hash: &str) -> Result<Option<(i64, String)>>;
pub fn add_files(tx: &Connection, rows: &[FileRow], user: &str) -> Result<()>;          // also deletes the uploads rows
pub fn unused_blobs(tx: &Connection) -> Result<Vec<String>>;   // deletes blobs rows nothing names, returns their hashes
// media.rs
pub fn kind(head: &[u8]) -> (&'static str, bool);  // mime, inline; ("application/octet-stream", false) otherwise
// config.rs
pub max_upload_mb: u64 /*25*/, pub storage_quota_gb: u64 /*5*/, pub upload_daily_mb: u64 /*500*/, pub no_uploads: bool
// app.rs
pub files: Store   // field of App
```

- [ ] **Step 1: Failing unit tests.** In `db.rs` tests: `migration_10_adds_file_tables` (a v9 database opens at `user_version` 10 with tables `blobs`, `uploads`, `files`); `unused_blobs_keeps_what_a_file_or_upload_names` (blob A named by a `files.hash`, B by a `files.thumb`, C by an `uploads` row, D by nothing → returns `[D]`, and D's row is gone); `count_upload_resets_on_a_new_day` (400 MB on day 1 ok, 200 MB more refused, 200 MB on day 2 ok, max 500 MB). In `files.rs`: `keep_moves_once` (two tickets with the same hash: one file at `path(hash)`, `tmp/` empty). In `media.rs`: `kind` gives `image/webp`, `image/avif`, `video/mp4`, `video/webm`, the existing picture and sound types with `inline == true`, and `<html>`, `<svg`, `%PDF` give `("application/octet-stream", false)`.
- [ ] **Step 2: Run** `cargo test -p schatter-server --lib`; the new tests fail to compile or fail.
- [ ] **Step 3: Implement** migration 10 exactly as §5.2, the functions above, the four flags, `Store::open` called where the data directory is opened in `lib.rs`.
- [ ] **Step 4: Run** the tests; all pass.
- [ ] **Step 5: Commit** `server: file store and schema`.

### Task 2: Upload

**Files:** Modify `server/src/files.rs`, `server/src/proto.rs`, `server/src/ws.rs`, `server/src/web.rs`, `server/src/app.rs`. Test `server/tests/protocol.rs`.

**Consumes:** Task 1.

**Produces:**

```rust
// proto.rs
ClientMsg::FileBegin { id: String, channel: String, size: u64, sha256: String }   // t: "file_begin"
ServerMsg::FileTicket { id: String, url: String }                                 // t: "file_ticket"
pub struct Limits { …, pub upload: u64, pub upload_chunk: usize, pub files_per_msg: usize }
pub fn limits(cfg: &Config) -> Limits      // replaces the constant LIMITS; upload = 0 with --no-uploads
pub const UPLOAD_CHUNK: usize = 512 * 1024; pub const FILES_PER_MSG: usize = 10;
FEATURES gains "files"
// files.rs
pub enum Piece { Stored, Done, WrongOffset(u64), Mismatch, Unknown }
pub struct Tickets { /* Mutex<HashMap<String, Open>> */ }
impl Tickets {
    pub fn open(&self, user: &str, size: u64, hash: &str) -> Option<String>; // None: 4 open already
    pub fn pending_bytes(&self) -> u64;                                      // sizes of open tickets
    pub async fn put(&self, store: &Store, db: &Db, ticket: &str, at: u64, piece: &[u8]) -> Piece;
}
// app.rs: pub tickets: Tickets
// web.rs: PUT and OPTIONS /api/upload/{ticket}?at=
// test helpers in protocol.rs
async fn http(server: &TestServer, method: &str, path: &str, body: &[u8]) -> (u16, String, Vec<u8>); // status, headers, body
impl Client { async fn upload(&mut self, server: &TestServer, channel: &str, bytes: &[u8]) -> String; } // returns the hash
```

`file_begin` checks, in this order: uploads on (`uploads_off`), text channel with `view` and `send` (existing `self.channel`), not a DM (`no_files_in_dm`), not timed out (existing check of `send`), `size` 1..=max (`too_large`), `storage_used + pending_bytes + size <= quota` (`quota`), `count_upload` (`daily_limit`), ticket available (`rate_limited`). It uses the action rate bucket. `Perm::Attach` joins this list in Task 3.

`put`: expired or missing ticket → `Unknown`; `at != written` → `WrongOffset(written)`; piece longer than `UPLOAD_CHUNK` or past `size` → `Mismatch` and discard; append and hash; at `size`: compare hash, `media::kind` on the first 64 bytes, `Store::keep`, `Db::finish_upload` → `Done`. Statuses as §6.1. The route's body limit is `UPLOAD_CHUNK`.

- [ ] **Step 1: Failing test** `files_are_uploaded_in_pieces` in `protocol.rs`:
  - 1.2 MB of bytes, three pieces: 204, 204, 201; `http_get` is not used yet, so assert through a second `file_begin` of the same bytes that it also gets a ticket (never "have it").
  - Second piece sent with `at: 0` → 409 with body `{"at":524288}`; continuing from there ends in 201.
  - Wrong `sha256` → last piece 422; the ticket then gives 404.
  - A piece of 512 KiB + 1 → 413 or 422, never stored.
  - `size` of 25 MB + 1 → error `too_large`. `size: 0` → `too_large`.
  - Server started with `--max-upload-mb 1 --upload-daily-mb 2`: three 1 MB files → the third `file_begin` is `daily_limit`.
  - Quota with open tickets (Review Focus 4), as unit tests because the quota flag counts in GB: in `files.rs`, `pending_bytes` sums the open tickets; in `ws.rs`, `fn fits(used: u64, pending: u64, size: u64, quota: u64) -> bool` refuses `fits(4, 4, 3, 10)` and accepts `fits(4, 3, 3, 10)`.
  - Two members upload the same bytes at once, pieces interleaved: both end in 201 (Review Focus 2).
  - `file_begin` in a DM channel → `no_files_in_dm`; by a timed-out member → the code `send` gives; with `--no-uploads` → `uploads_off` and `ready.limits.upload == 0`.
  - A fifth open ticket → `rate_limited`.
  - `OPTIONS /api/upload/x` → 204 with `Access-Control-Allow-Methods` containing `PUT` and `Access-Control-Allow-Origin: *`.
- [ ] **Step 2: Run** `cargo test -p schatter-server --test protocol files_are_uploaded_in_pieces`; fails.
- [ ] **Step 3: Implement.** `proto::limits(cfg)` is used where `proto::LIMITS` was (`app.rs:282`).
- [ ] **Step 4: Run**; passes, and the whole suite passes.
- [ ] **Step 5: Commit** `server: upload in pieces against a ticket`.

### Task 3: Attaching to a message

**Files:** Modify `server/src/ws.rs` (`check_meta`, `send`, `META_RESERVED` loses `files`), `server/src/app.rs` (`Perm::Attach`, `"attach"`, default everyone, not allowed in DMs), `server/src/proto.rs`, `server/src/db.rs`. Test `protocol.rs`.

**Produces:**

```rust
// proto.rs
pub struct FileRef { pub id: String, pub h: String, pub n: String }
Message.files: Vec<FileRef>            // skipped when empty; live attachments with current names
// ws.rs
struct MetaFile { h: String, n: String, s: u64, t: Option<String> }
MetaInfo gains files: Vec<MetaFile>, dir: String   // dir "/" when missing
pub fn valid_file_name(s: &str) -> bool;  pub fn valid_folder(s: &str) -> bool;   // §8.3
// db.rs
pub fn live_files(&self, msg_ids: &[&str]) -> Result<HashMap<String, Vec<FileRef>>>;
```

Every place that builds a `Message` for a client (history, `messages_get`, live `send`, edit) fills `files` from `live_files`.

- [ ] **Step 1: Failing tests.** Unit, next to the existing `check_meta` test: accepts the example of §6.2; refuses 0 files, 11 files, `h` not 64 hex, `n` of `a/b`, `..`, 256 bytes or with `\n`, `s: 0`, `w` without `ht`, `sp: 1`, `dir` of `maps`, `/a//b`, nine levels, a 65-byte segment. Protocol test `a_message_carries_files`:
  - A uploads and sends with empty `content` → B receives the message with `files: [{id, h, n}]`; history gives the same.
  - A sends naming a hash B uploaded → refused. A names a hash nobody uploaded → refused. `s` different from the real size → refused. `t` naming a 100 KB upload → refused.
  - The same upload cannot be attached a second time (its `uploads` row is gone) → refused.
  - A channel where `attach` is limited to moderators: member's `file_begin` → `forbidden`; `ready` lists `attach` in `can` for those who have it.
  - `dir: "/maps"` from a plain member → refused; from a moderator → accepted.
  - A message with `files` into a DM → `no_files_in_dm`.
- [ ] **Step 2: Run**; fail.
- [ ] **Step 3: Implement.** The `files` rows are written in the transaction that stores the message.
- [ ] **Step 4: Run**; pass.
- [ ] **Step 5: Commit** `server: files attached to messages, attach permission`.

### Task 4: Download

**Files:** Modify `server/src/web.rs`, `server/src/app.rs`, `server/src/proto.rs` (`Ready.file_key: String`), `server/src/db.rs`, `server/src/limits.rs`. Test `protocol.rs`.

**Produces:**

```rust
// app.rs
pub fn file_key(&self, user: &str) -> String;          // makes or returns the member's key; called when ready is built
pub fn key_owner(&self, key: &str) -> Option<Member>;  // None once dropped
// keys are dropped 10 minutes after the member's last session closed, at once on kick, ban and leave
// db.rs
pub fn channels_of_blob(&self, hash: &str) -> Result<Vec<String>>;  // channels with a files row naming it as hash or thumb
// web.rs
GET /f/{hash}/{name}?k=      // name ignored
```

`Content-Disposition`: `inline` or `attachment`, then `; filename*=UTF-8''` and the percent-encoded current name from the URL's `{name}` after `valid_file_name`; an invalid name gives the header without a file name. One `Range: bytes=a-b|a-|-n` → 206 with `Content-Range`; anything else in `Range` → the whole file. The body is streamed from disk, not read into memory.

`limits.rs`: `Guarded::poll_write` resets `idle` when it wrote at least one byte.

- [ ] **Step 1: Failing test** `files_are_served_to_those_who_may_see_them`:
  - B (member of the channel) gets the bytes back, with every header of §7.2 present; a PNG is `image/png` and `inline`; a file starting `<html>` is `application/octet-stream` and `attachment`.
  - No `k`, a made-up `k`, a 63-digit hash → 404.
  - C, who cannot view the (private) channel, with C's own valid key → 404.
  - A's view is removed (ACL change) → A's next request 404. B is kicked → B's key 404 (Review Focus 5).
  - `Range: bytes=10-19` → 206, 10 bytes, `Content-Range: bytes 10-19/{size}`.
  - Name `a"b\r\nX-Evil: 1.txt` percent-encoded in the path → response has no `X-Evil` header; name `größe.txt` → `filename*=UTF-8''gr%C3%B6%C3%9Fe.txt` (Review Focus 3).
  - The thumbnail hash is served under the same rules.
  - After reconnecting, `ready.file_key` is the same as before.
- [ ] **Step 2: Run**; fails.
- [ ] **Step 3: Implement.** Unit test in `limits.rs`: a `Guarded` over a duplex stream that only writes for longer than `IDLE_TIMEOUT` (tokio `start_paused`) is not closed; one that neither reads nor writes is.
- [ ] **Step 4: Run**; pass.
- [ ] **Step 5: Commit** `server: file download with a member key`.

### Task 5: Lifetimes

**Files:** Modify `server/src/ws.rs` (edit, delete, purge on ban, channel delete), `server/src/db.rs`, `server/src/app.rs`, `server/src/lib.rs` (hourly task), `server/src/proto.rs`. Test `protocol.rs`.

**Produces:**

```rust
ServerMsg::FileChanged { channel: String, msg: String, files: Vec<FileRef> }   // t: "file_changed", to the channel's audience
// db.rs, all tx; each returns the hashes to unlink (via unused_blobs)
pub fn drop_files_of_message(tx: &Connection, msg: &str, keep: &[&str]) -> Result<Vec<String>>;  // keep: hashes that stay
pub fn drop_files_of_channel(tx: &Connection, channel: &str) -> Result<Vec<String>>;
pub fn drop_stale_uploads(&self, before: i64) -> Result<Vec<String>>;
// purge_messages and delete_message call drop_files_of_message for what they delete
```

`Session::commit` (or the callers) passes returned hashes to `app.files.remove` after the commit. Edit: the new `meta.files` hashes must be a subset of the original signed `meta.files`; rows not in it are dropped; rows a moderator dropped earlier are not brought back.

- [ ] **Step 1: Failing test** `files_go_when_their_message_goes`:
  - A deletes the message → download 404, the file is gone from `{data}/files/` (the test knows the data directory).
  - The same bytes in two messages (uploaded twice): deleting one keeps the download working through the other; deleting both removes the file (Review Focus 2).
  - Edit removing one of two files → `file_changed` with one entry reaches B; the removed one is 404. An edit adding a hash → refused.
  - Ban with purge removes the banned member's files. Deleting the channel removes its files.
  - Unit test in `db.rs`: `drop_stale_uploads` removes an unattached upload of 25 hours ago and keeps one of 23 hours ago.
- [ ] **Step 2: Run**; fails.
- [ ] **Step 3: Implement**, with the hourly task (`tokio::time::interval(3600 s)`) calling `drop_stale_uploads(now - 24 h)` and `files.remove`.
- [ ] **Step 4: Run**; pass.
- [ ] **Step 5: Commit** `server: files live as long as their message`.

### Task 6: Client library

**Files:** Create `client/src/lib/files.ts`, `client/scripts/files.check.mjs`. Modify `client/src/lib/protocol.ts`, `client/src/lib/server.svelte.ts`, `client/src/lib/settings.svelte.ts`.

**Produces:**

```ts
// protocol.ts
export interface MetaFile { h: string; n: string; s: number; m: string; w?: number; ht?: number; t?: string; sp?: true }
export interface FileRef { id: string; h: string; n: string }
Message.files?: FileRef[];  Limits.upload, upload_chunk, files_per_msg;  Ready.file_key;  Perm gains 'attach'
// files.ts (no DOM except thumbnail)
export function stripMetadata(bytes: Uint8Array): Uint8Array;   // JPEG: drops APP1, APP13; PNG: drops tEXt, iTXt, zTXt, eXIf; else unchanged
export async function sha256Hex(bytes: BufferSource): Promise<string>;
export async function thumbnail(file: Blob): Promise<{ blob: Blob; w: number; h: number } | null>; // null: not a picture the browser decodes
export function validFileName(s: string): boolean;  export function validFolder(s: string): boolean;
// server.svelte.ts
export interface ShownFile extends MetaFile { id?: string; name: string; gone: boolean }
upload(channelId: string, file: File, opts: { spoiler: boolean; onProgress(sent: number, of: number): void; signal: AbortSignal }): Promise<MetaFile>;
sendMessage(channelId, text, fields)   // fields gains files?: MetaFile[], dir?: string
filesOf(m: Message): ShownFile[];      // signed meta.files joined with m.files by h
fileUrl(hash: string, name: string): string;                 // `${base}/f/${hash}/${encodeURIComponent(name)}?k=${fileKey}`
checkedUrl(hash: string, name: string): Promise<string>;     // fetch, hash, compare; blob: URL; rejects on mismatch; cached per hash
// settings: stripLocation: boolean = true
```

`upload`: strip (if `settings.stripLocation`), hash, thumbnail (upload it first the same way), `file_begin` → wait for `file_ticket` with the same `id` or its error, `PUT` pieces of `limits.upload_chunk` with `?at=`; on a failed request or 409 continue from the server's `at` (up to 5 tries per piece); 201 ends it. `file_changed` updates `files` of the loaded message.

- [ ] **Step 1: Failing check** `client/scripts/files.check.mjs` (pattern of `markup.check.mjs`): a hand-built JPEG (SOI, APP0, APP1 "Exif", APP13, DQT stub, SOS, data, EOI) comes back without APP1 and APP13 and otherwise byte-identical; a hand-built PNG with `tEXt` and `eXIf` chunks loses exactly those; a truncated JPEG and arbitrary bytes come back unchanged; `sha256Hex` of `abc` is `ba7816bf…15ad`; name and folder rules with the cases of Task 3.
- [ ] **Step 2: Run** `node client/scripts/files.check.mjs`; fails.
- [ ] **Step 3: Implement** `files.ts`, then the `ServerConn` methods.
- [ ] **Step 4: Run** the check and `pnpm --dir client check`; both clean.
- [ ] **Step 5: Commit** `client: upload, file addresses, checked pictures`.

### Task 7: Files in chat

**Files:** Create `client/src/components/Attachments.svelte`. Modify `client/src/components/Chat.svelte`, `ChannelSettings.svelte` (the `attach` row), `SettingsDialog.svelte` ("Remove location data from photos"), `Icon.svelte` (`clip`, `download`, `file`), `e2e/smoke.mjs`.

**Consumes:** Task 6. `Attachments.svelte` takes `{ conn: ServerConn; message: Message }`.

Behaviour is §8.5. Decisions the spec leaves open:

- Test ids: `attach` (paperclip), `attach-file` (hidden input, `multiple`), `chip` (waiting file), `chip-spoiler`, `chip-remove`, `file-image`, `file-tile`, `file-download`, `file-gone`, `file-spoiler` (the cover), `viewer`.
- A file over `limits.upload` or an 11th file is refused in the composer with a sentence, before any upload. A zero-byte file likewise.
- The send button is disabled while an upload runs; removing a chip aborts its upload.
- Thumbnails and the viewer use `checkedUrl`; a mismatch shows "This file is not what its sender signed." instead of the picture.
- `<video>` and `<audio>` use `fileUrl` directly with `preload="none"`; which player from the server's `Content-Type` is unknown to the client, so it goes by `m` (the signed claim): `video/*` → video, `audio/*` → audio.
- Text of a removed file: "File removed".

- [ ] **Step 1: Failing smoke steps**, after 'an edit replaces the text everywhere and verifies':
  - `'a picture attached to a message shows as a thumbnail for the others'`: owner sets a PNG on `attach-file`, the chip appears, send; guest sees `file-image` with `naturalWidth > 0`.
  - `'a file that is no picture is offered for download'`: a `.txt`; guest sees `file-tile` with name and size; fetching its `href` in the page returns the same text.
  - `'a spoiler stays covered until clicked'`.
  - In the DM step: `attach` is absent.
- [ ] **Step 2: Run** the smoke test (command in the session notes: build client, build server, `SCHATTER_BIN=… NODE_PATH=… node e2e/smoke.mjs`); the new steps fail.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** smoke, `pnpm --dir client check`, `node client/scripts/files.check.mjs`; all pass.
- [ ] **Step 5:** Add a "Files" section to `docs/testing.md` (real phone photo and its location data, a 25 MB file, video seeking, paste, drop, phone, a slow line) and a paragraph to `docs/ARCHITECTURE.md` where it says "one file" (now one data directory). Commit `client: files in chat`.

**Stage 1 ends here and can be deployed.**

---

# Stage 2: the browser

### Task 8: Server side of the browser

**Files:** Modify `server/src/proto.rs`, `server/src/ws.rs`, `server/src/db.rs`. Test `protocol.rs`.

**Produces:**

```rust
ClientMsg::FilesList { channel: String }                              // t: "files_list"
ServerMsg::Files { channel: String, entries: Vec<FileEntry> }         // t: "files"
pub struct FileEntry { pub id, folder, name, hash: String, pub thumb: Option<String>, pub size: i64,
                       pub mime: String, pub uploader: String, pub ts: i64, pub msg: String }
Action::FileMove { file: String, from: String, folder: String, name: String }   // k: "file_move"; from: folder and name before, e.g. "/maps/a.zip"
Action::FileDelete { file: String, name: String }                     // k: "file_delete"; name: folder and name, as above
pub struct Storage { pub used: i64, pub quota: i64 }
Ready.storage: Option<Storage>                                        // admins only
// db.rs
pub fn files_of(&self, channel: &str, limit: usize) -> Result<Vec<FileEntry>>;   // newest first, limit 5000
pub fn file(&self, id: &str) -> Result<Option<FileEntry>>;   // FileEntry needs the channel: add pub channel: String, skipped in Files
pub fn move_file(tx: &Connection, id: &str, folder: &str, name: &str) -> Result<()>;
pub fn delete_file(tx: &Connection, id: &str) -> Result<Vec<String>>;            // hashes to unlink
```

Both actions: `manage_messages` in the file's channel, and the rank rule of `delete_message` in `ws.rs` applied to the file's uploader. The audit entry is the signed act and the server adds nothing to it, so the client states where the file was (`from`, `name`) and the server refuses the act when that is not where the file is now. The log then reads without the file still existing.

- [ ] **Step 1: Failing test** `moderators_keep_the_files_in_order`:
  - Moderator lists a channel: the entries of Tasks 3 tests' shape; a plain member's `files_list` → `forbidden`; a DM channel → `forbidden`.
  - `file_move` to `/maps` with a new name → B receives `file_changed` with the new `n`; a later list shows folder and name; the download still works.
  - Invalid folder or name → refused. Unknown id → refused. `from` that is not the file's current place → refused.
  - Moderator acting on the owner's file → `forbidden`; on a member's → ok; on their own → ok.
  - `file_delete` → `file_changed` with the file missing, download 404, bytes gone from disk, the message still in history.
  - After a moderator's delete, the author edits the text of that message → the deleted file stays gone.
  - The audit log lists both acts with signatures.
  - `ready.storage` present for the owner with `used` equal to the bytes uploaded, absent for a member.
- [ ] **Step 2: Run**; fails.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run**; pass.
- [ ] **Step 5: Commit** `server: file browser frames and actions`.

### Task 9: The browser dialog

**Files:** Create `client/src/components/FileBrowser.svelte`. Modify `client/src/lib/protocol.ts` (`FileEntry`, the two `Action`s, `Storage`), `server.svelte.ts`, `app.svelte.ts` (`Dialog` gains `{ kind: 'files'; channel?: string }`), `Dialogs.svelte`, `Sidebar.svelte` (server menu "Files", channel menu "Files"), `Moderation.svelte` (wording of the two acts in the log), `e2e/smoke.mjs`.

**Produces:**

```ts
// server.svelte.ts
fileEntries = $state.raw<Record<string, FileEntry[]>>({});   // per channel, filled by loadFiles, kept current by file_changed and new messages
loadFiles(channelId: string): void;
moveFile(id: string, folder: string, name: string): void;   // act
deleteFile(id: string): void;                               // act
managedChannels: Channel[]                                  // text channels with can 'manage_messages'
```

Layout and behaviour are §8.4. Decisions left open there:

- Test ids: `open-files`, `files-tree`, `files-list`, `files-row`, `files-upload`, `files-input`, `files-new-folder`, `files-menu`, `files-rename`, `files-move`, `files-delete`, `files-show`.
- The tree is built on the client from the entries' `folder` strings. A folder made with "New folder" lives in component state until a file is in it.
- Rename and "New folder" use the existing prompt pattern of `Dialogs.svelte`; Delete the existing confirm pattern.
- "Show in chat" closes the dialog and uses the existing jump to a message (as a reply's quote does).
- Upload from the browser calls `conn.upload` per file and one `sendMessage(channel, '', { files, dir })` per 10 files.
- The menu entries are shown only when `managedChannels` is not empty. Rows of files the member may not act on (rank rule) show only Download and Show in chat.
- The title bar shows `ready.storage` ("1.2 GB of 5 GB") when present.
- Sorting: name, size, date, uploader; a click toggles the direction; folders first. Not remembered.

- [ ] **Step 1: Failing smoke steps**, after the Stage 1 steps:
  - `'a moderator finds the file in the browser, renames and moves it'`: owner opens Files, sees the picture's name under the channel; renames → guest's chat shows the new name; "Move to… New folder `maps`" → the tree shows `maps`.
  - `'a file uploaded in the browser is announced in the channel'`: `files-input` in `maps` → guest sees a new message with the file.
  - `'a file deleted in the browser is marked as removed in chat'`: guest sees `file-gone`.
  - The guest has no `open-files`.
- [ ] **Step 2: Run** smoke; new steps fail.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** smoke and `pnpm --dir client check`; pass.
- [ ] **Step 5:** Add "File browser" lines to `docs/testing.md` (many files, long names, a phone-width screen, two moderators at once). Commit `client: file browser`.

---

## Not in this plan

The hosted server's part of §10 (files in `backup.sh`, sizes in `schatter-status`, quota against the container's disk) is done with the deploy of Stage 1, in the `box/schatter` runbooks, under their own rules.
