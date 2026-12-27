# Design: files and the file browser

Status: approved by the operator 2026-11-17. Replaces §6 of [everyday-completeness.md](everyday-completeness.md)
where the two differ; the differences are listed in [§11](#11-what-changes-against-the-older-design).

## 1. Intent

People want to hand each other files in a channel: a screenshot, a config, a map, a clip. Today
the only uploads are small pictures and soundboard sounds (256 KB, stored in the database).

The operator also wants what TeamSpeak has: a **file browser** in which admins and moderators see
every file of every channel as a tree, sort them into folders, rename, move and delete them, and
upload into a folder directly. A file posted in chat appears in the browser. A file uploaded in the
browser is announced in chat.

## 2. Goals, non-goals, anti-goals

**Goals**

- Attach files to a message in a text channel: paperclip, paste, drag and drop. Pictures show as
  thumbnails, audio and video get a player, everything else a tile with a download button.
- A file browser for moderators and admins: channels as the top level, folders below, a list of
  files with name, size, date and uploader. Upload, new folder, rename, move, delete, download,
  jump to the message.
- One file has one life: it is in the chat and in the browser, or in neither.
- Operator-set limits: size of one file, total storage, bytes per member per day, or no uploads.

**Non-goals** (not built now, nothing prevents them later)

- The browser for plain members.
- Empty folders, drag and drop between folders, selecting several files, search, download as zip.
- Previews of text, PDF or archives. Video poster frames. (Zoom in the picture viewer was built
  later: `client/src/lib/zoom.ts`.)
- Resuming an upload after the page was reloaded or the server restarted.

**Anti-goals** (would make it a failure even if it works)

- **Files in direct messages.** Decided by the operator: none, not even pictures.
- A file a moderator can store without the channel seeing it. Every upload is a message.
- A file reachable by someone who cannot view its channel, or by a link that outlives the session.
- An uploaded file that runs as a page of the application (HTML, SVG): it would have the
  identity key in reach.
- The server reading file contents beyond the first bytes that tell the type.

## 3. Constraints

- One binary, one data directory, one port. No second process, no object store.
- Messages are signed by their author and stored byte for byte; the server cannot rewrite one.
- The client talks to several servers from one page (`conn.base`), so every file request is
  cross-origin for all but one of them.
- The hosted instance sits behind an nginx that the project's agents may not touch. Its request
  body limit is unknown and assumed to be nginx's default of 1 MB.
- No cookies exist and none are added.
- Dependencies: `sha2`, `hex`, `tokio`, `axum` are there. A new one needs a reason.

## 4. Approaches

1. **Every file is an attachment of a chat message** (chosen). The browser's upload sends an
   ordinary signed message with the file attached. A table holds where each file currently sits
   (folder, name); folders, renaming and moving change only that table. Deleting the file takes
   it out of the message, deleting the message takes it out of the browser. One access check,
   one cleanup. Cost: no file without a message.
2. **Channel storage next to chat attachments.** Browser files live on their own and the server
   posts a system line about each upload. Needs system messages (they do not exist), a second
   access check and a second cleanup. Its only gain is silent storage, which is an anti-goal.
3. **Browser derived from the messages alone.** No table, so no folders, renaming or moving: the
   messages are signed. Does not meet the request.

The operator picked 1.

## 5. Storage

### 5.1 Bytes

`{data_dir}/files/ab/abcdef…` named by the SHA-256 of the content (first two hex digits as the
directory), mode 0600. Uploads in progress are written to `{data_dir}/files/tmp/`; that directory
is emptied when the server starts.

Not in the database: every backup copy would carry every file again, and deleting would not
shrink the database.

The existing small pictures and sounds (`avatars` table, `/api/avatar`, `/api/file`) stay as
they are.

### 5.2 Schema, migration 10

```sql
-- A file that is complete on disk.
CREATE TABLE blobs (
    hash TEXT PRIMARY KEY,          -- sha-256, hex
    size INTEGER NOT NULL,
    mime TEXT NOT NULL,             -- decided by the server, see 7.2
    ts   INTEGER NOT NULL
);
-- Who finished uploading what and has not attached it yet.
CREATE TABLE uploads (
    hash TEXT NOT NULL,
    user TEXT NOT NULL,
    ts   INTEGER NOT NULL,
    PRIMARY KEY (hash, user)
);
-- Where a file is: one row per attachment of a live message.
CREATE TABLE files (
    id         TEXT PRIMARY KEY,    -- ulid
    channel_id TEXT NOT NULL,
    folder     TEXT NOT NULL,       -- '/' or '/maps/old'
    name       TEXT NOT NULL,
    hash       TEXT NOT NULL,
    thumb      TEXT,                -- hash of the thumbnail
    size       INTEGER NOT NULL,
    uploader   TEXT NOT NULL,
    ts         INTEGER NOT NULL,
    msg_id     TEXT NOT NULL
);
CREATE INDEX files_channel ON files(channel_id, folder);
CREATE INDEX files_hash    ON files(hash);
CREATE INDEX files_thumb   ON files(thumb);
CREATE INDEX files_msg     ON files(msg_id);
ALTER TABLE users ADD COLUMN upload_day   INTEGER NOT NULL DEFAULT 0;  -- days since the epoch
ALTER TABLE users ADD COLUMN upload_bytes INTEGER NOT NULL DEFAULT 0;  -- begun on that day
```

A folder is a string on the file. A folder with no file in it does not exist.

### 5.3 Cleanup

A blob is needed while a `files` row names it as `hash` or `thumb`, or an `uploads` row names it.
Whatever removes `files` rows (deleting a file, editing or deleting a message, purging a member's
messages, deleting a channel) collects the hashes that are no longer needed in the same
transaction, deletes their `blobs` rows, and unlinks the files after the commit. `uploads` rows
older than 24 hours are removed by an hourly task, with the same collection.

If the server dies between commit and unlink, or between keeping a finished upload and recording
its blob, a file stays on disk without a row. The server removes such files when it next starts,
and logs how many there were and how many bytes they held.

## 6. Upload

### 6.1 Wire

```
ws    client → file_begin  {id, channel, size, sha256}
ws    server → file_ticket {id, url}                 or error
http  client → PUT {url}?at={offset}   body = next piece, at most limits.upload_chunk bytes
http  server → 204                     piece stored
              201                      last piece stored, size and hash match
              409 + {"at": n}          wrong offset; n is what the server has
              422                      size or hash wrong; the upload is discarded
              404                      no such ticket (expired, used, cancelled, server restarted)
ws    client → file_cancel {id}        the upload begun as `id` is given up
ws    client → send {…, meta: {"files":[…], "dir":"/maps"}}
```

- `file_begin` is checked like a `send` into `channel`: the channel is a text channel the member
  may `view`, `send` and `attach` in, the member is not timed out, the channel is not a direct
  message (`no_files_in_dm`). Then the limits of [§9](#9-limits). The day's bytes are counted here,
  when the upload begins, so an aborted upload still counts.
- `url` is `{base}/api/upload/{ticket}`. The ticket is 128 random bits and is the whole proof:
  no other credential is sent. It lives in memory, bound to user, size and hash, for 30 minutes
  or until the upload ends either way. At most 4 open tickets per member.
- A ticket also ends, with what it wrote, when its member sends `file_cancel` with the id of its
  `file_begin` (the client does when an upload is removed or fails for good; an unknown id is
  ignored), when the member's last connection closes, and when the member is kicked, banned or
  leaves. An abandoned upload would otherwise hold one of the four places for 30 minutes. The
  day's bytes stay counted. The hourly task also drops tickets that ran out.
- Pieces are sent one after the other. `limits.upload_chunk` is 512 KiB, so the upload passes a
  proxy with a 1 MB body limit. The server appends a piece only when `at` equals what it has,
  hashes while writing, and never accepts more than `size` bytes.
- After the last piece: the type is read from the first bytes ([§7.2](#72-headers)), the file is
  renamed into place (or dropped when the blob exists already), and `blobs` and `uploads` rows
  are written.
- The server never answers "I already have that". It would let any member test whether a given
  file was ever posted somewhere they cannot see.
- A thumbnail is uploaded the same way, as a second file.
- CORS: the route answers `OPTIONS` and allows `PUT` from any origin. The ticket is the
  credential, so the origin does not matter.

<!-- ponytail: tickets in memory, lost on restart; the client starts the file again -->

### 6.2 In the message

```json
{"files":[{"h":"<sha256>","n":"holiday.jpg","s":482113,"m":"image/jpeg",
           "w":2048,"ht":1536,"t":"<sha256 of the thumbnail>","sp":true}],
 "dir":"/maps"}
```

Both keys are part of `meta` and therefore signed. `files` leaves `META_RESERVED`.

`check_meta` accepts: 1 to 10 files; `h` and `t` 64 hex digits; `n` a file name
([§8.3](#83-names-and-folders)); `s` a positive integer; `m` required, 1 to 100 bytes, shown by
clients and never trusted by the server; `w` and `ht` 1 to 65535, both or neither; `sp` (spoiler) `true` or missing; `dir` a folder, `/`
when missing. `content` may be empty when there is a file.

On `send` the server then requires, for every file: an `uploads` row of this member for `h` (and
for `t`), `s` equal to the blob's size, the thumbnail at most 64 KB and of a picture type. It
needs `attach` in the channel and refuses a direct message. In the same transaction as the
message it writes one `files` row per file with `folder = dir` and deletes the `uploads` rows.

`ttl` (feature `files_ttl`) is how many seconds the files are kept: a whole number from 60 to
2 592 000 (thirty days), only beside `files`; without it they stay. The server counts from when the
message reached it (`at`) and writes the end into `files.expires`. From that moment it hands the
file to nobody and names it in no message; a sweep every ten seconds deletes the rows, 200 at most
at a time, unlinks what no other message still has (§5.3) and sends `file_changed` for each message.
The message stays, and the clients say that its files expired, not that someone removed them. An
edit cannot change `ttl`: what the readers were told is what holds. While a file is there a browser
may keep it in its cache no longer than it lasts. **It is no way to take something back**: whoever
opened the file may have saved it, and a back-up of the server from before has it still.

`dir` is where the files start. The table is what counts afterwards. A `dir` other than `/`
needs `manage_messages` in the channel: only those who see the tree put things into it.

### 6.3 What the client does before uploading

- Hash with WebCrypto.
- Pictures: a thumbnail on a canvas, longest edge 480 px, JPEG or WebP, at most 64 KB; `w` and
  `ht` from the picture. GIFs get a still thumbnail and play when opened.
- Location data: JPEG loses its APP1 and APP13 segments and PNG its `tEXt`, `iTXt`, `zTXt` and
  `eXIf` chunks before hashing, unless the setting "Remove location data from photos" (on by
  default) is off. A phone photo otherwise tells the channel where it was taken.
- The server never decodes a picture.

## 7. Download

### 7.1 Who may

`GET {base}/f/{hash}/{name}?k={file_key}`

- `file_key` is 128 random bits per member, kept in memory, sent in `ready` to each of the
  member's connections, and dropped 10 minutes after the last of them closed (and when the
  member is kicked or banned, at once). A copied link stops working soon after its owner left;
  a reconnect or a reload keeps the same addresses, so the browser's cache holds and a playing
  video survives a network blip. A server restart makes new keys. It is a query parameter
  because `<img>` and `<video>` send no headers.
- The server maps the key to the member and answers only if a `files` row with this `hash` or
  `thumb` is in a channel the member may `view` now. Knowing a hash is not enough.
- `name` is not looked at. The save dialog gets the name of the newest attachment of this hash in
  a channel the member may view (none for a thumbnail), so a link cannot rename a file.
- Anything else is 404, never 403: the answer must not say whether the file exists. The 404 is
  empty and carries only `Access-Control-Allow-Origin: *`, so a page from another address can
  tell it from a network error.

### 7.2 Headers

Every answer carries all of these.

| Header | Value |
|---|---|
| `Content-Type` | From the first bytes, by `media.rs`: PNG, JPEG, GIF, WebP, AVIF, MP4, WebM, MP3, Ogg, WAV, FLAC. Everything else `application/octet-stream`. Stored in `blobs.mime` at upload. |
| `Content-Disposition` | `inline` for the types above, `attachment` for everything else. SVG, HTML, XML and PDF are therefore never shown by the server's address. |
| `Content-Security-Policy` | `default-src 'none'; sandbox` |
| `X-Content-Type-Options` | `nosniff` |
| `Cache-Control` | `private, max-age=600` |
| `Cross-Origin-Resource-Policy` | `cross-origin` |
| `Access-Control-Allow-Origin` | `*` |

Ten minutes is as long as a key lives after its member's last session; a browser on a shared
computer does not keep the file for longer.

The last two are what the existing picture route does, for the same reason: the page may come
from another server's address. The key in the URL is the protection, not the origin.

Range requests with one range are answered (seeking in video). `media.rs` learns WebP, AVIF,
MP4 and WebM.

The page's own CSP has `media-src 'self' blob:`; it gains `https: http:` like `img-src`.

`limits.rs` closes a connection whose client sent nothing for 60 seconds. A download that takes
longer must not be cut: bytes the client takes count as activity too. A client that takes
nothing for 60 seconds is still closed.

### 7.3 Checking what arrived

For thumbnails and for pictures opened in the viewer the client fetches the bytes, hashes them
and compares with the signed `h` or `t` before showing them, so a server cannot swap a picture.
Other downloads and streamed audio and video are not checked.

## 8. The file browser

### 8.1 Who and what

Whoever has `manage_messages` in a channel (moderators and up unless the channel's access list
says otherwise) sees that channel in the browser. Direct messages are never in it. A voice
channel has no files.

New permission `attach`, default everyone, in the channel access dialog like the others. It
governs attaching in chat and uploading in the browser alike.

### 8.2 Wire

```
client → files_list {channel}
server → files      {channel, entries: [{id, folder, name, hash, thumb?, size, mime,
                                         uploader, ts, msg}]}
client → act  {"k":"file_move","file":id,"from":"/a.zip","folder":…,"name":…}   rename, move, or both
client → act  {"k":"file_delete","file":id,"name":"/maps/a.zip"}
server → file_changed {channel, msg, files: [{id, h, n}]}    to everyone who views the channel
```

- With `files_list {channel: ""}` (feature `files_all`) the owner and admins, who see every
  channel anyway, get the files of all channels in one list: `files {channel: "", entries,
  more?}`, the newest first, each entry with the `channel` it is in. It is cut at the same 2000
  rows, and `more: true` says that it was. Conversations are not in it, nor anything left of a
  channel that is gone. A moderator is refused, also one who manages the files of every channel
  there is: which channels exist beyond those is not theirs to learn.
- `Message` gains `files: [{id, h, n}]`: the attachments that still exist, with their current
  names. It is set by the server and not signed. An entry of the signed `meta.files` whose `h` is
  missing there was removed; the client shows "file removed" in its place.
- `file_move` and `file_delete` are signed actions like every other step of moderation (new
  variants of `Action`, signed in `actions.ts`, committed with an `Audit`). They need
  `manage_messages` in the file's channel and follow the rule of deleting a message: not against
  a file whose uploader has the same or a higher role, except one's own. The act states where
  the file was (`from`, `name`) and is refused when that is not where it is, so the log entry
  reads before and after without the file. Both cause `file_changed`. A file cannot be moved
  to another channel: its message is in this one.
- The author of a message removes their own attachment by editing the message: the new
  `meta.files` is a subset of the signed original, and an edit never adds a file. A file a
  moderator removed stays removed whatever the edit lists. That path also sends `file_changed`.
- `ready` gains `storage: {used, quota}` for admins; the browser shows it.
- Features gain `files`. `limits` gains `upload`, `upload_chunk`, `files_per_msg`; `upload` is 0
  when uploads are off. `proto::LIMITS` is a constant today and becomes a value built from the
  flags.

<!-- ponytail: files_list returns the whole channel in one frame, capped at 2000 rows (`MAX_FILES_LIST`), newest first; paging when a channel gets there -->

### 8.3 Names and folders

- Name: 1 to 255 bytes, no `/`, `\` or control characters, not `.` or `..`.
- Folder: `/`, or `/` followed by one to eight names of at most 64 bytes joined by `/`.
- Two files in one folder may have the same name. Pasted screenshots are all called `image.png`,
  and a file is known by its id.

### 8.4 Interface

For the owner and admins the tree starts with **All channels**, which is also where the browser
opens from the server menu: one flat list without folders, the newest first, with the channel of
each file as a column that leads to that channel, sortable by every column, and a field that
filters by name. Renaming, moving within the channel, deleting and "Show in chat" work there as
in a channel; uploading and new folders need one. While it is open it is asked for again when a
file anywhere changes, by the web client at most once a second, by the native client one answer
at a time.

Opened from the server menu ("Files") and from a channel's menu ("Files", opening at that
channel). A wide dialog:

```
┌ Files ───────────────────────────────────────────── 1.2 GB of 5 GB ─ × ┐
│ ▾ # general            │ # general / maps                               │
│     /                  │ [Upload] [New folder]                          │
│   ▾ maps               │ Name            Size     Date        From      │
│       old              │ ▸ old                                          │
│ ▸ # screenshots        │ de_dust.zip     14 MB    2026-11-17  Simon   ⋯ │
│ ▸ # mods-only  🔒      │ layout.png      310 KB   2026-11-16  Anna    ⋯ │
└────────────────────────┴────────────────────────────────────────────────┘
```

- Left: the channels the member manages, each opening into its folders. Right: the folders and
  files of the chosen folder, sortable by a click on a column head.
- `⋯` on a file: Download, Rename, Move to… (a list of the channel's folders, and "New folder"),
  Show in chat, Delete (asks first).
- "Upload" and dropping files on the list send a message into the channel with the files
  attached and `dir` set to the open folder, with empty text. More than 10 files become several
  messages. That message is the announcement.
- "New folder" asks for a name and opens it. It exists once a file is in it; leaving it empty
  makes it disappear, and the dialog says so.
- The dialog updates from `file_changed` and from new messages while it is open.

### 8.5 In chat

- Composer: paperclip, paste, drag and drop. Files wait as chips above the input with a progress
  bar and a remove button; sending waits for the uploads. The paperclip is absent in direct
  messages and where `attach` is missing or uploads are off.
- Pictures: thumbnails in a grid, space reserved from `w` and `ht` so the list does not jump. A
  click opens the picture large, with "Open original".
- Audio and video: the browser's player, `preload="none"`.
- Everything else: a tile with name, size and a download button.
- Spoiler: each chip in the composer has a toggle. A file marked so (`sp`) is blurred in chat,
  thumbnail or tile alike, until the reader clicks it; the click reveals it for that reader until
  the page is reloaded. It is signed with the message and cannot be changed afterwards. The
  browser shows no thumbnails and so blurs nothing.
- The name shown is the current one from `Message.files`.

## 9. Limits

| Flag (and `SCHATTER_…` variable) | Default | |
|---|---|---|
| `--max-upload-mb` | 25 | One file. |
| `--storage-quota-gb` | 5 | Sum of `blobs.size`. At the limit `file_begin` is refused with a reason; nothing is deleted. |
| `--upload-daily-mb` | 500 | Per member per day (UTC), counted at `file_begin`. |
| `--no-uploads` | off | `file_begin` is refused; old files stay readable. |

`file_begin` uses the rate bucket of actions.

## 10. Order of building, checks, and the hosted server

**Stage 1, files in chat:** sections 5, 6, 7, 9, the `attach` permission, `Message.files` and
`file_changed` for the author's own edits and deletions, §8.5.

**Stage 2, the browser:** `files_list`, `file_move`, `file_delete`, the audit entries, §8.4,
upload with `dir`.

Each stage is deployed on its own.

**Checks.** Protocol tests for every rule above that refuses something: wrong hash, too large,
over quota, over the day, no `attach`, direct message, timed out, attaching someone else's
upload, download without key, with a dead key, from a channel one cannot view, after the file
was deleted; a blob shared by two messages survives the deletion of one; headers of an HTML file.
Browser test: A attaches a picture, B sees the thumbnail; a moderator finds it in the browser,
renames it (B sees the new name), moves it, deletes it (B sees "file removed"); no paperclip in a
direct message. `docs/testing.md` gets what a person must look at: real photos, a 25 MB file over
a slow line, video seeking, phone.

**Hosted server** (in `box/schatter`, with the deploy of stage 1):

- `backup.sh` copies only the database. Files are added as one mirror
  (`rsync -a --delete data/files/ backups/files/`), without history: a database backup from last
  week restored today names files deleted since, and those show as missing. Written into the
  restore section.
- `schatter-status` shows the size of `data/files` and the free disk space. The quota default
  (5 GB) is checked against the container's disk before the deploy.
- No change to the unit's environment and none to nginx.

## 11. What changes against the older design

| §6 of everyday-completeness.md | Here | Why |
|---|---|---|
| One `PUT` with the whole file | Pieces of 512 KiB | The proxy's body limit. |
| `Cross-Origin-Resource-Policy: same-origin` | `cross-origin`, CORS open | One page, several servers. |
| `message_files(hash, msg_id)` | `files` with folder, name, id | The browser. |
| Files in direct messages | None | Operator's decision. |
| Poster frames | Not built | Not asked for. Zoom in the viewer was built later. |
| Ticket valid 10 minutes | 30 minutes | 25 MB in pieces over a slow line. |

## 12. Left to the builder

Module layout, names of functions and tests, how the pieces are appended (blocking task or async
file), how a range is parsed, the look of chips, tiles and the dialog within the existing styles,
and whether `Chat.svelte` (966 lines) gets a component of its own for attachments.
