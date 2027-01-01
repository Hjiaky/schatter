# Design: everyday completeness (roadmap step 2)

Status: **phases 0 to 7 are built, 8 and 9 are not.** Written as a proposal on 2026-11-16 against
commit `abf4c43`. The text below is still that proposal, with a note "as built" in the places
where the code was known to have gone another way; it was not rewritten after the fact.

| # | Phase ([§11](#11-build-order)) | Status | Feature tags | Where the code differs from this text |
|---|---|---|---|---|
| 0 | Foundations (§2) | built | `msg2`, `act` | The unsigned admin frames of §2.4 are not accepted for older clients: the server refuses them as `unsupported`. |
| 1 | Moderation (§3, §4.2) | built | `mod` | |
| 2 | Message actions (§4.1, §4.3–4.5) | built | `edit`, `reply`, `react` | |
| 3 | Read state, mentions, notifications while a client is open (§5.1–5.3, first half of §5.4) | built | `read`, `mention` | |
| 4 | Files and images (§6) | built | `files` | Built to [files.md](files.md), which replaces §6 where the two differ and adds a file browser. |
| 5 | Channel permissions, groups, rename, topic, order (§7) | built | `acl` | Channels are moved up and down with buttons, not dragged. |
| 6 | Direct messages (§8) | built | `dm` | The client asks the server for a conversation instead of computing its id (§8.2). |
| 7 | Camera (§9) | built | `camera` | Where it differs from §9: [§9.4](#94-as-built). Android watches and does not send. |
| 8 | Simulcast (§10) | built | `simulcast` | The spike (§10.4) carried in Chromium, for cameras and screens. What differs from §10: [§10.5](#105-as-built). The server's own estimate (§10.3, 3) is not built. |
| 9 | Web Push (second half of §5.4) | built | `push` | Off without `--web-push`. What differs from §5.4 stands at its end; how it works is in [ARCHITECTURE.md](../ARCHITECTURE.md#notifications-with-no-client-open). |

Checked on 2026-11-23 against `FEATURES`, the frames and the actions in `server/src/proto.rs` and
against what the client does with them. "Built" means that the feature is offered by the server
and used by the client; not every sentence of a section was held against the code.

Built since, and not described here: pictures of members and of the server (`avatar`; §14 still
lists avatars as waiting), who is connected and for how long (`presence`), the soundboard
(`sound`), the codec a screen share falls back to for a viewer who cannot show it (`codecs`),
conversations put away (`archive`), ephemeral messages (`eph`), pokes (`poke`), games at tables
(`table`, `table_switch`), writing in a voice channel (`voice_text`), a picture of one's own on
the card (`card`), cases (`cases`, `cases_switch`), the role between guest and moderator
(`regular`), and the desktop app ([desktop.md](desktop.md)). The protocol's own document,
[ARCHITECTURE.md](../ARCHITECTURE.md), describes them.

Roadmap entry, as it read when this was written ([ARCHITECTURE.md](../ARCHITECTURE.md#roadmap)):

> Message edit/delete/replies/reactions, file and image upload, mentions and notifications,
> direct messages, per-channel permissions, moderation (kick/ban), camera video, simulcast for
> screen shares.

This document turns that line into decisions: what each feature does, what goes over the wire,
what is stored, what is enforced, and in which order to build it. Decisions that are the
operator's taste rather than engineering were put to the operator on 2026-11-16 and are recorded
under [Decisions](#decisions).

## Contents

1. [Ground rules](#1-ground-rules)
2. [Foundations](#2-foundations) — needed by several features, built first
3. [Moderation](#3-moderation)
4. [Edit, delete, replies, reactions](#4-edit-delete-replies-reactions)
5. [Read state, mentions, notifications](#5-read-state-mentions-notifications)
6. [Files and images](#6-files-and-images)
7. [Per-channel permissions](#7-per-channel-permissions)
8. [Direct messages](#8-direct-messages)
9. [Camera video](#9-camera-video)
10. [Simulcast](#10-simulcast)
11. [Build order](#11-build-order)
12. [Testing](#12-testing)
13. [Running it: what changes for the operator](#13-running-it-what-changes-for-the-operator)
14. [Not in step 2](#14-not-in-step-2)
15. [Decisions](#decisions)
16. [Reference: frames, schema, limits](#reference)

---

## 1. Ground rules

The five principles in ARCHITECTURE.md decide most questions below. How they apply here:

| Principle | Consequence for step 2 |
|---|---|
| You are a key | No feature may need an account, e-mail or recovery flow. Bans are on keys and therefore weak by themselves; the invite is the real gate (§3). |
| Authors sign what they say | Everything a person *states* is signed by them and verifiable by every client: edits, deletions, reactions, replies, attachments (by hash), moderation actions. The server keeps ordering and enforcement, never authorship. |
| One binary, one file, one port | No second process, no object store, no image service. Uploads make "one file" into "one data directory" (§6) — the only principle this step bends. |
| Nothing phones home | No link previews, no emoji CDN, no third-party push by default (§5.4 is the one place a third party could enter, and it is opt-in). |
| Path to E2EE and federation (steps 4, 5) | Nothing may depend on the server *reading* content, beyond what it does today. Routing data (who is mentioned, what a message replies to, which files it carries) lives in a signed, structured `meta` next to the content, so content can become ciphertext later without redesign. Server-side thumbnails, link unfurling and content scanning are out for that reason alone. |

Two more, from how the code is built today:

- **The client is not always the server's own.** One client talks to many servers, so a client
  built from version N meets servers of version N±k. Every feature is negotiated (§2.2) and
  must degrade to "not offered", never to a broken view.
- **Community scale.** Design target is a server with up to ~1 000 members, ~100 online, a few
  dozen in voice. Where a choice is simple because of that, the ceiling is named.

## 2. Foundations

Five pieces that more than one feature needs. They ship first and change nothing visible.

### 2.1 Schema migrations

Today `db.rs` runs one `CREATE TABLE IF NOT EXISTS` script; a column cannot be added.

- `PRAGMA user_version` holds the schema version. Version 1 = today's schema.
- `MIGRATIONS: &[&str]`, applied in order inside one transaction each at startup.
- A database **newer** than the binary: the server refuses to start with a clear message
  (today it would run and misbehave).
- An older binary does **not** start on a migrated database: it refuses it like any database
  newer than itself. A rollback therefore means restoring the copy described next, and loses
  what was written after the migration; §13 says so.
- Before migrating, the server copies the database file to `schatter.db.pre-v{n}` once
  (`VACUUM INTO`), next to the database; `n` is the schema version it migrates to. One file,
  removed by the operator when satisfied.

### 2.2 Feature negotiation

`ServerInfo` (sent in `challenge` and `ready`, served at `/api/info`) gains
`features: ["msg2", "act", "edit", "reply", "react", "mod", "read", "mention", "files", "acl", "dm", "cam", "simulcast", "push"]`
— one tag per independently shipped capability. `PROTOCOL_VERSION` stays 1.

- Client: UI for a feature exists only if the server lists it. Unknown `t` in server frames is
  already ignored (`server.svelte.ts`, `default:` branch).
- Server: unknown `t` from a client already yields `bad_request`. Unknown **fields** are
  ignored by serde, which stays.
- Limits the client must respect are sent too: `limits: {content, upload_bytes, files_per_msg,
  …}` so they are not compiled into a client that then meets a server configured differently.

### 2.3 Message v2: signed `meta`

Replies, attachments and mentions change what a message means, so they must be covered by the
author's signature. Rather than a new signed format per field, a message gets one opaque,
signed side-channel:

```
schatter-msg-v2\n{server_id}\n{channel_id}\n{msg_id}\n{ts}\n{meta}\n{content}
```

- `meta` is a **string**: compact JSON chosen by the client, sent, stored and re-sent
  byte for byte. The signature covers those bytes, so no canonical-JSON rules are needed, now
  or in federation. It must not contain a raw newline (compact JSON never does); max 4 096 bytes.
- The server parses `meta` to validate and index it, never to rewrite it. Unknown keys are
  kept and ignored (forward compatibility), known keys are validated strictly.
- Keys in step 2: `re` (reply target), `files` (attachments), `at` (mentioned users),
  `all` / `here` (group pings). Defined in their sections. A server refuses each of them
  (`unsupported`) until the version that validates it, so nothing unchecked is ever stored
  under a name that is trusted later.
- A message **without** meta is still sent and signed as v1. A v1-only client on a newer
  server therefore keeps verifying ordinary messages and only shows the richer ones as
  unverified.
- `content` may be empty when `files` is not.

### 2.4 Signed actions and the audit log

Moderation and administration are statements too ("I, admin A, ban key K"). Today they are
unsigned frames; the server could attribute anything to anyone, and nothing records who did what.

One generic frame replaces a dozen bespoke ones:

```
client → server   act { id, ts, act, sig }
signed payload    schatter-act-v1\n{server_id}\n{id}\n{ts}\n{act}
```

- `act` is a compact-JSON **string** (same trick as `meta`), e.g.
  `{"k":"ban","user":"…","until":null,"reason":"spam","purge":3600}`.
- `id` is a client-chosen ULID, unique in the audit log: a replayed or retried action is
  recognised and answered idempotently.
- The server verifies the signature, checks authority (§3.1, §7), applies the action in the
  same transaction that appends it to `audit_log(seq, id, actor, ts, at, act, sig)`.
- Result: a moderation history every admin can read and **verify**, that a server operator
  cannot fake, and that is the raw material for step 5 ("membership and permissions as signed
  events").
- The existing unsigned admin frames (`channel_create`, `channel_delete`, `server_rename`,
  `invite_create`, `set_role`) stay accepted for older clients and are logged with `sig = NULL`
  ("unsigned, legacy client"). New clients use `act` only.

Action kinds are listed in the [reference](#actions).

### 2.5 Audiences: who receives a frame

Today `App::broadcast` sends every frame to every session. Private channels and direct
messages need the opposite default.

- `App::audience(channel) -> impl Iterator<Session>`: sessions whose user may **view** that
  channel. Until §7 ships it returns everyone, so behaviour does not change.
- `broadcast_channel(channel, msg)` for everything that belongs to a channel: messages, edits,
  deletions, reactions, voice state of that channel. `broadcast` remains for server-wide facts
  (member list, server name).
- Every request that names a channel goes through one `can(user, perm, channel)` check
  (`history`, `send`, `voice_join`, file download, …). One function, one place to get wrong.
- **Resync:** when what a user may see changes (role, group, kick, an ACL edit), the server
  simply sends that user's sessions a fresh `ready`. The client already rebuilds all state from
  `ready` on reconnect. Ceiling: an ACL edit re-sends `ready` to every online session; fine at
  community scale, a diff protocol is the upgrade if a server ever has thousands online.

### 2.6 Small prerequisites

- **`--trust-proxy`**: take the client address from `X-Forwarded-For` (rightmost untrusted
  hop). Today, behind nginx, every connection has the proxy's address, so the per-address
  connection limit is switched off (`config.rs`, `per_ip_limit`) and nothing can be throttled
  per address. Needed by §3.5. Off by default: without a proxy the header is attacker-chosen.
- **Former members:** `users` rows are never deleted (old messages need a name). `status`
  column: `member | left | kicked | banned`. `ready.members` lists `member` only; a client that
  meets an unknown author asks `members_get {ids}` and gets `{id, name, gone: true}`.
- **Leaving:** `act {"k":"leave"}`. There is no way to leave a server today.

## 3. Moderation

Closes "known gap" 1 and most of 2 in ARCHITECTURE.md. First in the build order because the
hosted instance is on the open internet with no way to remove anyone.

### 3.1 Authority

A fourth rung on the existing ladder: `owner > admin > mod > member`. `Role` is already an
ordered enum; `require(Role::Mod)` just works.

| May | member | mod | admin | owner |
|---|:-:|:-:|:-:|:-:|
| Delete others' messages, time out, kick, voice-mute, voice-disconnect | | ✓ | ✓ | ✓ |
| Ban, unban, list and revoke invites, read the audit log | | ✓ | ✓ | ✓ |
| Create invites | setting | ✓ | ✓ | ✓ |
| Channels, groups, channel permissions (§7) | | | ✓ | ✓ |
| Appoint mods | | | ✓ | ✓ |
| Appoint admins, rename server, server settings | | | | ✓ |

**One rule for targets:** you may act only on someone strictly below you. Mods cannot touch
mods, nobody touches the owner. This single comparison replaces a permission matrix.

Custom *authority* roles ("moderator who may also manage channels") are deliberately absent;
see §7 for why groups cover the real need.

### 3.2 Actions

| Action | Effect |
|---|---|
| **Time out** `{user, until, reason?}` | Until `until` the user can read but not send, edit, react, upload, speak, share or DM (as built: they are taken out of voice and cannot join it, so they do not listen either). Stored in `users.muted_until`. The lightest tool, so it gets used instead of a ban. Max 28 days. |
| **Kick** `{user, reason?}` | `status = kicked`, all sessions closed with `error{code:"kicked"}`, voice left. To return they need an invite again (immediately possible on `--open` servers — kick is a warning, not a wall). |
| **Ban** `{user, until?, reason?, purge?}` | Row in `bans`; `status = banned`; sessions closed. Admission checks bans before anything else. `purge` = seconds of their recent messages to delete (`0`, 1 h, 24 h, 7 d, all). |
| **Unban** `{user}` | Removes the ban; the user is `kicked` (needs an invite). |
| **Delete message** | See §4.2: a signed deletion by the moderator. |
| **Voice mute / disconnect** `{user}` | Engine drops the user's upstream audio and video (`Peer.gagged`), or removes the session. Shown to everyone as a distinct "muted by moderator" state so it is not mistaken for self-mute. |
| **Invite list / revoke** | §3.4. |

Every one is an `act` (§2.4), so each lands in the audit log with actor, target, reason, time
and signature.

**Purge** deletes rows server-side on the authority of the one signed ban action and
announces `purged {user, since_seq}`; clients drop matching messages. Attachments lose their
references and are collected (§6.6).

### 3.3 What a ban is worth

An identity is a free key pair, so a ban by key alone stops nobody determined. The design
relies on three things together and says so in the UI:

1. **The invite is the gate.** A banned person needs a *new invite* for a new key. Therefore:
2. **Invite accountability.** `users.invite` records the code each member joined with. The
   ban dialog shows "joined 3 days ago through an invite by Ada (12 uses)" and offers
   *revoke that invite* and *show everyone who joined through it*.
3. **Address throttle (optional, memory only).** The ban dialog has "also block their network
   address for 24 h". The server keeps the last address per session in memory, never on disk,
   and refuses handshakes from it for the duration. Needs `--trust-proxy` behind nginx.
   Deliberately short and unpersisted: addresses are shared and personal data.

For `--open` servers the gate does not exist, so two throttles apply to *new identities* only:
at most 3 per address per hour and `--max-joins-per-hour` (default 30) in total. Beyond that,
an open server under attack should be closed (`--open` off, existing members unaffected).

### 3.4 Invites

- `invite_list` → `[{code, created_by, created_at, max_uses, uses, expires_at}]`.
- `act {"k":"invite_revoke","code":…}` deletes the row.
- `act {"k":"invite_create",…}` replaces the unsigned frame; default in the dialog becomes
  *7 days, unlimited uses* instead of *forever* (gap 1: "invites never expire unless the creator
  says so").
- Server setting `invites_by: mod | member` (default `mod`; today it is admin-only).

### 3.5 Break glass

- **Lost owner key:** `schatter --reset-owner` (run on the server, needs the data directory)
  writes a new claim token and prints the claim link; the previous owner becomes admin when it
  is used. Authority over the file system is authority over the server anyway; today a lost
  owner key means a server nobody can administer.
- **Owner transfer:** `act {"k":"role","user":…,"role":"owner"}` by the owner, who becomes
  admin. Confirmed by typing the server name.

### 3.6 Interface

- Member context menu (right-click / long-press on a name anywhere): *Message* (§8),
  *Time out…*, *Kick from server…*, *Ban…*, *Role ▸*. Entries the viewer may not use are absent, not grey.
- Server menu → **Moderation**: tabs *Members* (search, role, joined, invited by), *Bans*,
  *Invites*, *Audit log* (newest first, each entry with a "signature valid" mark, filter by
  actor or target).
- A timed-out user sees a banner in the composer: "You are timed out until 18:40. Reason: …".

## 4. Edit, delete, replies, reactions

### 4.1 Edit

- Only the author. No time limit.
- `edit {channel, id, ts, meta, content, sig}` with
  `schatter-edit-v1\n{server_id}\n{channel_id}\n{msg_id}\n{ts}\n{meta}\n{content}`.
- Server checks: author owns the message, `ts` is newer than the previous edit, `meta.re`
  unchanged, `meta.files` a subset of the original (an edit may remove attachments, not add),
  same length rules as a new message.
- **Stored:** the row's `content`, `meta`, `edit_ts`, `edit_sig` are overwritten. The original
  text and signature are **not kept** — people edit to remove what they regret. There is no
  edit history.
- **On the wire:** `Message` gains `edit: {ts, sig}`. A client verifies an edited message with
  the edit payload instead of the original one. Live: `edited {channel, id, content, meta, edit}`.
- `seq` does not change: an edit does not reorder, does not mark the channel unread and does
  not notify. Mentions added by an edit do not ping.
- What a malicious server can do: withhold an edit or show an older signed version. It cannot
  invent one. Same class as "withhold or reorder" in today's threat model.

Interface: ↑ in an empty composer edits your last message; inline editor, Enter saves, Esc
cancels; "(edited)" after the time, hover shows when.

### 4.2 Delete

- The author, or anyone who may moderate the channel (§3.1 / `manage_messages`).
- `delete {channel, id, ts, sig}` with `schatter-del-v1\n{server_id}\n{channel_id}\n{msg_id}\n{ts}`,
  signed by whoever deletes.
- **Stored:** the row stays as a tombstone — `content = ''`, `meta = NULL`, `sig = ''`,
  `del_by`, `del_ts`, `del_sig` set. Text and attachments are gone for good. The tombstone keeps
  the message id taken (the UNIQUE constraint), so the original signed message cannot be replayed
  into the channel later, by a retrying client now or a relay in step 5.
- History never returns tombstones. Live: `deleted {channel, id, by, ts, sig}`; clients remove
  the message. Deleted messages leave no "message deleted" placeholder, except inside a reply
  that pointed at them ("original message was deleted").
- A deletion by a moderator is also written to the audit log.

### 4.3 Replies

- `meta.re = "<msg_id>"`. Target must exist, be in the same channel and not be deleted at send
  time.
- Flat: a reply is an ordinary message with a pointer. No threads (see §14).
- Rendering: one quoted line above the message (author, start of text or "📎 image"); click
  jumps to the original.
- The client may not have the original loaded. Two additions to history:
  - `messages_get {channel, ids}` (≤ 50) → full signed messages, plus `gone: [ids]` for
    deleted ones. Used for reply previews; results are cached.
  - `history` gains `after` and `around` next to `before`. **Jump** replaces the loaded
    window with the page around the target and shows a "Jump to present" bar; while detached,
    new messages only count as unread. (Also what mentions and, later, search need.)
- Replying pings the original author like a mention unless the replier unticks "@ notify".

### 4.4 Reactions

- `react {channel, id, emoji, on, ts, sig}` with
  `schatter-react-v1\n{server_id}\n{channel_id}\n{msg_id}\n{ts}\n{+|-}\n{emoji}`.
- Stored: `reactions(msg_id, user, emoji, ts, sig)`, primary key on the first three. Removing
  deletes the row.
- In history a message carries a summary, `reactions: [{e, n, me}]` — small, unsigned, asserted
  by the server. The signed detail is fetched when someone opens "who reacted":
  `reactions_get {id}` → `[{user, emoji, ts, sig}]`, verified on receipt. Live updates
  (`reaction {…, sig}`) are always verified.
- Known limit: after someone removes a reaction, a malicious server could replay the old signed
  "add". Accepted and documented; closing it needs the hash-linked log of step 5.
- **Emoji:** Unicode only, no custom emoji (they are an upload feature with moderation needs).
  Server-side check without an emoji database: ≤ 32 bytes, every code point inside the emoji
  blocks, ZWJ, VS16, skin tones, keycap or tag ranges. That admits a few nonsense sequences,
  which are harmless, and rejects text.
- Limits: 20 distinct emoji per message; own bucket of 20 reactions per 10 s.
- **Picker:** a grid with categories, a recent row and search by name. Data is generated at
  build time from Unicode's `emoji-test.txt` and loaded as its own chunk — no dependency, no
  network. (As built: the generated `client/src/data/emoji.json` is checked in, the 600 KB
  source file is not; `client/scripts/emoji.mjs` regenerates it. A server test checks that
  every emoji in it passes the server's validation.)

### 4.5 Formatting

A markdown subset, rendered by the client only ([decision 5](#decisions)): `**bold**`,
`*italic*`, `` `code` ``, fenced code blocks, `||spoiler||`, `> quote`, and bare URLs as links.
No headings, lists, tables, images, raw HTML or `[text](url)` links (a link always shows where
it goes). Nothing changes on the wire or in the signature: `content` stays the text as typed,
and an old client shows the raw characters.

- One small hand-written tokenizer in the client producing a tree that Svelte renders as
  elements — never `{@html}`, so a message cannot inject markup. No dependency.
- Links: `http:` and `https:` only, `rel="noopener noreferrer"`, opened in a new tab.
- Code blocks: monospace, horizontal scroll, copy button; no syntax highlighting.
- Mentions (§5.2) are resolved before formatting and are not parsed inside code.

## 5. Read state, mentions, notifications

### 5.1 Read state moves to the server

Unread markers live in `localStorage` per browser today, so the phone and the laptop disagree
and the server cannot know whether a mention was seen.

- `read {channel, seq}` (debounced by the client) → `read_state(user, channel, seq)`, kept at
  the maximum. Echoed to the user's other sessions.
- `Channel` in `ready` gains `read_seq` and `mentions` (unread messages that ping me).
- Nobody else learns what you have read: no read receipts, in channels or DMs.
- First `ready` after the upgrade: the client uploads its local positions once, then drops
  the local store.

### 5.2 Mentions

- In the text: `<@{user_id}>`. In `meta`: `at: [user_id, …]` (≤ 20). The token is what clients
  render (as the member's *current* name); the list is what the server routes on, so routing
  still works when content is ciphertext (step 4).
- The server rejects ids that are not members who can view the channel, and indexes
  `mentions(user, channel, seq)`.
- `meta.all` (everyone who can view) and `meta.here` (those online). Need the `mention_everyone`
  permission (mods and up by default). Stored as a flag on the message, not as one row per member.
- Composer: `@` opens a filtered member list (name, then id prefix to tell namesakes apart);
  the textarea shows `@Name`, the client substitutes tokens on send.
- A message that pings me has a highlighted background; the channel shows a count badge instead
  of the plain unread dot; the server icon in the rail shows the sum.

### 5.3 Notification settings

Per server and per channel: `all` · `mentions` (default) · `none`. DMs default to `all`.
Stored on the server (`notify_prefs(user, scope, level)`) so they follow the identity across
devices and are available to push (§5.4). A global "Do not disturb" switch is local to a client.

### 5.4 Delivery

**While a client is open** (no server work beyond the events above):

- System notification through the Notification API when the window is not focused. Permission
  is requested from the settings toggle, never on load.
- Title prefix `(3)`, favicon dot, optional sound (own short Opus file, in the binary).
- `tag = msg_id`, so several tabs of one browser show one notification.

**While no client is open — Web Push.** This is the only feature in step 2 that cannot be
built without someone else's infrastructure: a browser only wakes for its vendor's push
service (Mozilla, Google, Apple). The design keeps what leaks to a minimum:

- Opt-in twice: the operator starts the server with `--web-push`, and each user enables it per
  device. Off, nothing changes and the README's "no third party involved anywhere" stays true.
- Payloads are end-to-end encrypted to the browser (RFC 8291) and contain only
  `{server_id, channel_id, seq}`. The service worker wakes, shows "New message on ‹server
  name›" from its own stored names, and fetches nothing. The push service learns that *this
  browser got a ping at this time* and nothing else.
- Server: VAPID key pair in `meta`, `push_subs(user, endpoint, p256dh, auth, created_at)`,
  one HTTPS POST per notification with a small queue and a per-user rate limit (1 per 30 s,
  coalesced). Dead endpoints (404/410) are removed. `p256`, `aes-gcm`, `hmac` and `sha2` are
  already in the dependency tree; a minimal HTTP client is not and would be added.
- Client: a service worker (also what makes the app installable as a PWA).

It was not part of step 2 and was built in January 2027 ([decision 1](#decisions)). The desktop
and mobile apps of step 3 solve the same problem differently (a connection of their own). What
differs from the above: the payload is the channel's id alone, filled up to one length, since a
worker belongs to one server and reads no `seq`; `push_subs` has one row an endpoint and no
time; a member has eight browsers at most; the crypto is `aws-lc-rs`, which TLS brought, and the
HTTP client is a request written by hand; nothing is sent to who has a client connected.

## 6. Files and images

### 6.1 Where bytes live

**Content-addressed files in the data directory:** `data/files/ab/cd…` named by SHA-256, plus
metadata in SQLite.

Rejected: blobs inside the SQLite file. It would keep "one file" literally true, but every
backup copy (`.backup`, 14 kept by the hosted instance's timer) would carry every upload
again, a 100 MB video would sit in the WAL, and deleting would not shrink the file without
`VACUUM`. Immutable content-addressed files are trivially incremental to back up and free
their space when unlinked. The principle becomes "one binary, one data directory, one port".

### 6.2 Upload

No cookies exist and none are added, so HTTP needs its own short-lived proof:

```
ws    client → file_begin  {id, size, sha256}
ws    server → file_ticket {id, url, expires}      or error (quota, size, timed out, …)
http  client → PUT {url}    body = the bytes        (streamed; progress and cancel in the UI)
http  server → 204                                  after size and hash matched
ws    client → send { … meta: {"files":[…]} … }
```

- The ticket is 128 random bits, single use, 10 minutes, bound to user, size and hash. The
  server streams to `data/files/tmp/`, hashes while writing, aborts at `size + 1` bytes, and
  renames into place only if size and hash match.
- The client always uploads; the server never answers "I already have that". Deduplication
  happens silently on disk. (An "already have it" answer would let any member test whether a
  given file was ever posted anywhere on the server, including in DMs.)
- Uploaded but never attached: removed after 24 h.

### 6.3 Attachment in a message

```json
{"files":[{"h":"<sha256>","n":"holiday.jpg","s":482113,"m":"image/jpeg",
           "w":2048,"ht":1536,"t":"<sha256 of thumbnail>"}]}
```

Part of `meta`, therefore signed: the author vouches for exactly these bytes. Up to 10 per
message. The server checks every `h` and `t` is a completed upload **by this user**, and
records `message_files(hash, msg_id)` for access checks and garbage collection.

### 6.4 Thumbnails and metadata are the client's job

- The **uploading client** makes the thumbnail (canvas, longest edge 480 px, WebP or JPEG,
  ≤ 64 KB) and uploads it as a second blob. The server never decodes an image: no decoder
  attack surface, no CPU spikes, and it keeps working when files are encrypted in step 4.
- `w`/`ht` let the list reserve space, so history does not jump while images load.
- **Location data:** by default the client strips EXIF from JPEG (drop APP1/APP13) and the
  text/EXIF chunks from PNG before hashing. A photo from a phone otherwise carries GPS
  coordinates to everyone in the channel. Setting: "Remove location data from photos" (on).
- Video: poster frame from a `<video>` element where the browser can decode it; otherwise a
  generic tile.

### 6.5 Download — the dangerous part

User files served from the application's own origin are the classic way to lose everything:
an uploaded HTML or SVG file opened in a tab would run with access to the identity key in
browser storage. Every file response therefore carries, without exception:

| Header | Value | Why |
|---|---|---|
| `Content-Security-Policy` | `sandbox; default-src 'none'` | Even if rendered, it runs in an opaque origin with no scripts. |
| `X-Content-Type-Options` | `nosniff` | |
| `Content-Type` | decided by the **server** from magic bytes, from a short allow-list; else `application/octet-stream` | The client's claim (`m`) is display only. |
| `Content-Disposition` | `inline` only for the allow-list (PNG, JPEG, GIF, WebP, AVIF, MP4, WebM, MP3, Ogg, WAV, FLAC); otherwise `attachment` | Never inline: SVG, HTML, XML, PDF. |
| `Cache-Control` | `private, max-age=31536000, immutable` | Content-addressed. |
| `Cross-Origin-Resource-Policy` | `same-origin` | |

- **URL:** `/f/{sha256}/{name}?k={file_key}`. `file_key` is a random per-session token handed
  out in `ready` and dead when the session ends, so a copied link stops working. A query
  parameter is needed because `<img>` and `<video>` cannot send headers.
- **Authorisation per request:** key → user; then "does a message this user can view reference
  this hash?" (`message_files` joined with `can(view)`). Being able to guess or know a hash is
  never enough.
- Range requests are supported (video seeking).
- **Integrity:** for images and thumbnails the client fetches, hashes (WebCrypto) and compares
  with the signed `h` before showing; a server cannot swap a picture. Large downloads and
  streamed video are not verified in step 2; the UI marks only verified media as such.

### 6.6 Limits, quota, cleanup

| Flag | Default | |
|---|---|---|
| `--max-upload-mb` | 25 | One file. |
| `--storage-quota-gb` | 5 | All files. At the limit uploads are refused with a clear error; nothing is deleted automatically. |
| `--upload-daily-mb` | 500 | Per user per 24 h, counted in the database (a user has up to 8 connections, so a per-connection bucket would not do). |
| `--no-uploads` | off | |

A file is deleted when its last referencing message is deleted (edit, delete, purge, channel
delete). Admins see used / quota in server settings.

### 6.7 Interface

Paste, drag and drop, or the paperclip. Files appear as chips above the composer with progress
and a remove button; the message is sent when uploads finish. Images render as thumbnails in a
grid (1–4 per row), click opens a viewer with zoom and *open original*. Audio and video get
native players with `preload="none"`. Everything else is a tile with name, size and a download
button. A "spoiler" toggle per file blurs the thumbnail until clicked.

## 7. Per-channel permissions

### 7.1 The model: allow-lists, no deny

Discord's model — roles with permission bits, channel overrides that allow and deny, a
precedence order nobody can recite — answers questions a community server rarely has and
makes "who can see this?" hard to answer. Schatter's model has two ideas:

- **Authority** is the ladder of §3.1 and is not configurable per channel.
- **Audience** is configurable per channel: for each channel permission, either *inherit the
  server default* or *exactly this list* of groups and people.

There is no "deny". Keeping one person out of a channel everybody can see is moderation
(time out, ban), not channel configuration. So `can(user, perm, channel)` is:

```
owner or admin                         → yes (stated in the dialog: "Admins can always see it")
timed out and perm is not `view`       → no
perm is not `view` and not can(view)   → no (nothing can be done in a channel one cannot see)
list := acl(channel, perm)  or, if none, acl(server default, perm)
user ∈ list, or any of the user's groups ∈ list, or role ≥ a role named in list → yes
```

Admins bypass because they could add themselves anyway; pretending otherwise would be a
false promise. Genuinely private conversation is a DM (§8), and from step 4 an encrypted one.

### 7.2 Channel permissions

| Permission | Text | Voice | Server default |
|---|:-:|:-:|---|
| `view` — see the channel, its history, who is in it | ✓ | ✓ | everyone |
| `send` — post, edit own, reply | ✓ | | everyone |
| `react` | ✓ | | everyone |
| `attach` — upload files | ✓ | | everyone |
| `mention_everyone` | ✓ | | mods |
| `speak` — send audio (without it: listen only) | | ✓ | everyone |
| `share` — screen and camera | | ✓ | everyone |
| `manage_messages` — delete others' messages here | ✓ | | mods |

Typical uses: private channel = `view` → [group *raid*]; announcements = `send` → [mods];
"no uploads from newcomers" = server default `attach` → [group *trusted*].

### 7.3 Groups

Named sets of members: `groups(id, name, color)`, `group_members(group, user)`. A group grants
nothing by itself; it exists to be named in an audience (and shown as a coloured tag on
members). Managed by admins; `Member` gains `groups: [id]`. This is the "role" most communities
actually want — *raiders*, *DMs*, *trusted* — without the authority questions.

### 7.4 Wire and storage

- `channel_acl(channel, perm, subject)`; `subject` is `u:{user_id}`, `g:{group_id}` or
  `r:{role}`. No rows for a (channel, perm) pair = inherit. Channel `''` holds server defaults.
- `ready.channels` contains only channels the user can view. Each carries
  `can: ["send","attach",…]` computed for that user, so the client never evaluates rules; it
  hides what is not in the list.
- Admins read and write lists with `acl_get {channel}` and `act {"k":"acl_set", channel, perm,
  subjects | null}`. Any change triggers a resync (§2.5).
- Enforced at: `ready`, `history`, `messages_get`, `send`/`edit`/`react`, `file_begin`, file
  download, `voice_join`, the voice engine (a peer without `speak` has its upstream dropped at
  forward, exactly like a moderator mute; `screen_start`/`camera_start` are refused without
  `share`), voice state broadcasts (occupants of a channel you cannot view are not sent), and
  mention validation.
- Losing `view` of a voice channel while inside removes you from it.
- A list can only be emptied on purpose. A group named on a list cannot be deleted, and the
  entry of someone who left stays: no rows means "inherit", so a list that lost its last entry
  by accident would open the channel to everyone.

### 7.5 While the channel dialog exists

Not on the roadmap line, but absent today and needing the same dialog: **rename**, **topic**
(one line under the channel name, ≤ 200 chars), **reorder** (drag in the sidebar) —
`act {"k":"channel_update", id, name?, topic?, position?}`. Categories are not included (§14).

### 7.6 Interface

Channel settings → **Access**: per permission a row "Everyone (server default)" with *Change*;
changing opens a picker of groups and members. A lock icon marks channels whose `view` is
restricted. Server settings → **Groups** (create, colour, members) and **Defaults**.

## 8. Direct messages

### 8.1 Scope

A DM is a private conversation between **two members of the same server**, stored on that
server. Talking to someone you share no server with is federation (step 5), and DMs here are
not end-to-end encrypted until step 4.

**Changed in December 2026:** they are encrypted now, ahead of step 4, where both people have a
client that can ([dm-encryption.md](dm-encryption.md), which also says why the scheme below that
was turned down here was built after all). What follows is what was decided at first.

That last point is said in the product, not hidden: the first time a DM is opened, and
permanently in its header menu — "Direct messages are private from other members. The person
running this server could read them until end-to-end encryption arrives." No interim
"lightweight" encryption is built: a static key-agreement scheme now would have to be migrated
away from in step 4 and would advertise a guarantee it cannot keep (no forward secrecy, keys in
the browser of a client the server itself serves).

### 8.2 Mechanics

- A DM is a channel of kind `dm` with a **deterministic id**:
  first 24 hex chars of `SHA-256("schatter-dm-v1\n{server_id}\n{lower user_id}\n{higher user_id}")`.
  There are no duplicates. As built, the client does not compute the id (hashing in a browser
  needs a secure context, which a server on plain HTTP in a LAN is not): it asks with
  `dm_open {user}` and the server answers `dm {channel, peer, …}`. The row is created then,
  and listed in `ready.dms` once it has a message.
- Its audience is exactly the two participants — admins do **not** bypass (§7.1's bypass is for
  channels). No frame of the protocol hands DM content to anyone else.
- Everything of §4–§6 works unchanged because a DM *is* a channel: signatures (the channel id
  is in every payload), edit, delete (own messages only; moderators have no power here),
  replies, reactions, files, read state. Mentions are pointless and disabled.
- `ready.dms: [{channel, peer, last_seq, read_seq}]` lists conversations that have messages.
- The same two people on two servers have two separate conversations. The client labels a DM
  with the server it belongs to.

### 8.3 Unwanted contact

- **Who may DM me:** per server, `everyone` (default) or `nobody`. `nobody` still allows
  replies in conversations I started.
- **Block** (`block {user, on}`, stored on the server per user): their DMs are rejected with
  "cannot be delivered" (they are not told why); their messages in channels are collapsed
  ("blocked message — show") by my client. Blocks are private.
- A timed-out member cannot send DMs. Rate limit for *starting* conversations: 5 new peers per
  10 minutes, so a new account cannot spray the member list.
- Moderators act on reports made out of band; an in-app report flow would require showing them
  DM content and is not in step 2.
- If the peer leaves or is banned, the conversation stays readable and the composer says why
  sending is off.

### 8.4 Interface

A "Direct messages" section above the channel list of each server, ordered by last activity,
with unread counts; *Message* in the member context menu and profile card. DMs always notify
(§5.3) unless muted per conversation.

Calls in DMs (ringing, 1:1 voice) are not in step 2 (§14).

## 9. Camera video

### 9.1 Engine

Camera is a third thing a participant may publish, built exactly like the screen share.

- `Kind` gains `Camera`; `Peer` gains a second upstream slot state machine (`ScreenIn`
  generalised to `VideoIn { kind }`); budgets become `[Budget; 4]`.
- Negotiation mirrors the screen: `camera_start` → server offers a slot → client attaches its
  capture → `voice_sdp`. `camera_stop` tears it down. `VoiceState` gains `camera: bool`.
- Stream label `cam-` + base64url(user id), next to `screen-…`.
- Watching stays **opt-in at the protocol** (`watch {user, kind, on}` generalises
  `screen_watch`, which remains as an alias): nobody receives video they did not ask for,
  and the client never asks by itself. A camera tile is a still until it is clicked (§9.3).
- Upstream cap `--camera-max-mbit` (default 2.5). `--max-video-publishers` per channel
  (default 16) bounds what one room can cost.
- A camera is video only; its sound is the microphone track that already exists.

**Stills.** While its camera is on, the publishing client draws its own preview onto a canvas
every 30 s and sends it as `camera_snap {data}`: a JPEG of at most 320×180 and 32 KiB,
base64 in the frame. The server checks size, the JPEG magic bytes and the rate (one per 20 s
per session), never decodes it, keeps the latest one per publisher in memory only, and relays
it as `camera_snap {user, data}` to the sessions in that voice channel; someone joining gets
the kept ones. `camera_stop`, leaving the channel or a disconnect drops it and tells the
others. Stills are not written to disk and not signed — they are media, like the video
itself, and gone with the call. The client shows one through a `blob:` URL of type
`image/jpeg` in an `<img>`, nothing else.

### 9.2 Cost

Had every camera played for everyone, ten people at 1.5 Mbit/s would be 135 Mbit/s through the
server and 13.5 Mbit/s down to each participant, and camera could not ship without simulcast.
With click-to-watch a camera costs what a screen share costs today: one stream to those who
asked. The stills are noise next to that: ten cameras at 15 KiB every 30 s are about 5 KiB/s
to each participant. Camera therefore ships with one layer and does not wait for the
simulcast spike; the worst case (everyone clicks everyone) is the 135 Mbit/s above, bounded by
`--max-video-publishers`, and is what phase 8 then makes cheap.

### 9.3 Client

- A stage above the chat (the existing `ScreenStage`, generalised): screens large, people as
  a strip or grid of tiles. A tile shows the avatar when that person's camera is off, the
  latest still (with a camera mark) when it is on, and live video once clicked; a second
  click goes back to the still and stops the stream. Own picture mirrored and marked.
- The publisher is told before the first start that everyone in the voice channel sees a
  still every 30 s whether or not they watch; the button's recording state covers both.
- Device and resolution (360p / 720p / 1080p, 15 / 30 fps) in settings, with a live preview.
  The first time, the preview is shown **before** anything is sent. The camera never starts by
  itself, is stopped on leaving the channel, and the button shows the recording state at all
  times.
- Phone: front/back switch.
- A participant without `share` (§7.2) has no camera button.

### 9.4 As built

ARCHITECTURE.md → "Cameras" says how it works. What came out otherwise than
planned above:

- **`camera_snap` without `data` does not exist.** `voice_state` without
  `camera` says that a camera is off, to the same people and at the same
  time, so a second way to say it would only be one more to get wrong.
- **`watch` is an addition, `screen_watch` stays.** The clients use `watch`
  for cameras alone, so that a screen is asked for in the same words from
  every server.
- **Tiles are for cameras that are on.** Everyone else already sits around
  the fire of the voice stage and stands in the channel's list; a third row
  of faces said nothing new.
- **A still may stand upright**, 320 a side, since a phone's camera does.
- **The question comes every time**, not once, unless it is switched off in
  the settings: what stands behind one changes from call to call.
- **`limits.watched`** (9) bounds what one person watches, screens and
  cameras together. The plan bounded only the room, and a connection has a
  number of lines it can hold.
- **The cap of the room counts screens and cameras together**, as
  `--max-video-publishers` says.
- **No window of its own** and no key: a face is small enough for the stage,
  and a key turns a camera on unseen.
- The button of someone who may not share is there and off, and says why, as
  the one for screens does; a guest has none.
- The engine's `ScreenIn` became `VideoIn`, one per kind; what a viewer's
  line needs for §10 (a layer) goes into `TrackOut` as planned there.

## 10. Simulcast

### 10.1 What it is for

Today every viewer of a screen gets the sharer's one encoding; a viewer on a weak connection
gets a frozen picture (ARCHITECTURE.md: "simulcast layers are planned"). With simulcast the
publisher's browser encodes two or three resolutions at once and the server forwards, per
viewer, the one that fits.

| Source | Layers (rid) | Notes |
|---|---|---|
| Camera | `h` 720p ~1.5 Mbit · `m` 360p ~400 kbit · `l` 180p ~150 kbit | `m` dropped when capturing at 360p. |
| Screen | `h` as chosen today · `l` half resolution, ≤ 15 fps, ~500 kbit | Two layers: a third costs the sharer CPU for little gain; text needs `h` anyway. |

The publisher's browser drops upper layers by itself when its uplink is short.

### 10.2 Server

`str0m` 0.25 supports simulcast in RTP mode: incoming streams carry their `rid`
(`StreamRx::rid`), and bandwidth estimation exists (`enable_bwe`, `EgressBitrateEstimate`).
What the engine adds:

- `TrackOut` gains `layer: Rid` (what is being forwarded) and `want: Rid` (target).
  `forward` drops packets of other rids.
- **Switching** happens only on a keyframe of the target layer: request one (PLI, throttled as
  today), keep forwarding the old layer until it arrives. That needs keyframe detection —
  the VP8 payload descriptor's P bit, H.264 NAL types 5/7 — about 40 lines, no decoder.
- **Continuity across a switch:** sequence numbers are already rebased per receiver. RTP
  timestamps need a per-switch offset (layers have independent bases). For VP8, picture id and
  `TL0PICIDX` must be rewritten to stay contiguous or decoders stall; H.264 needs nothing.
- Each layer has its own upstream budget.

### 10.3 Who decides the layer

1. **Intent (first):** the client says what it can use — `watch {user, kind, on, layer}` with
   `l | m | h | auto`, from the size of the tile on screen. Cheap, covers most of the benefit
   (§9.2's numbers come from intent alone).
2. **Client fallback (first):** the viewer's client watches its own receive statistics
   (`getStats`: freezes, loss, jitter-buffer delay) and asks for a lower layer; it probes
   upward again after 10 s of calm.
3. **Server estimate (later):** enable `str0m`'s bandwidth estimation on viewer connections
   and cap the layer from `EgressBitrateEstimate`. Faster and not dependent on the client's
   cooperation, but it changes congestion behaviour for every connection — its own change,
   after 1 and 2 have run in real use.

### 10.4 Risks, and the spike that comes first

- **Publishing simulcast into a server-made offer.** Today the server offers a slot and the
  client attaches a track to the transceiver that offer created. Browsers fix the number of
  encodings when a transceiver is created; for one created by a remote offer, the offer itself
  must announce the layers (`a=rid … recv`, `a=simulcast:recv …`). Whether each browser then
  really sends several layers is **not verified** — it is the assumption this whole section
  rests on. **Spike before anything else:** one page, one
  `str0m` offer with simulcast receive, three browsers. Fallback if it fails anywhere: the
  client creates the publishing transceiver itself (`sendEncodings`) and sends an offer — a
  second negotiation direction the engine does not have today.
- **Screen simulcast in Chrome** has historically been restricted for screen content; the spike
  covers it. If it cannot be had, screens stay single-layer and only cameras are layered.
- **Codec:** layers are VP8 or H.264 as today. SVC (VP9/AV1 with one stream and built-in
  layers) would be the more elegant mechanism and is rejected for now: uneven browser support
  for screen content and it requires parsing the AV1 dependency descriptor.
- Clients or browsers without simulcast publish one layer; everyone gets it. Exactly today's
  behaviour, so the feature only ever adds.

**The spike, on 2026-12-27.** One page and one `str0m` 0.25 offer with `a=rid … recv` and
`a=simulcast:recv l;m;h`, answered by Chromium 159 the way the client answers (the track put into
the transceiver the offer made). It carries, for cameras and for screens (a drawn page marked
`text` and `detail`, and a real `getDisplayMedia` of a virtual display), in VP8 (libvpx) and H.264
(OpenH264): `getParameters()` shows one encoding for each rid, every rid arrives under its own
SSRC with a 15 bit picture id and `TL0PICIDX`, and `encodings[i].active` turns each off and on
without a new offer; a size that is turned on begins with a whole picture. Found on the way:

- A whole picture asked of one size comes for all that are sent.
- H.264 is sent only where the client puts it first in the offer, as without simulcast.
- Each size is made in three temporal layers unless `scalabilityMode` says `L1T1`: a screen of text
  took 2.0 Mbit/s with them and 1.1 without, as much as one that is sent in one size.
- With the large size alone turned on, Chromium starts it smaller on a guess of the line (268 of
  720 lines) and was still there half a minute later; told `maintain-resolution` for the first
  seconds it stays at 720.
- A `setParameters` whose slot the server takes away at the same moment may never be answered.

Firefox and WebKit are not on the machine this was tried on, and nothing was installed for it: they
are **not tried**. A browser that answers without simulcast sends one size to everyone.

### 10.5 As built

ARCHITECTURE.md → "Several sizes of one picture" says how it works. What came out otherwise than
planned above:

- **The client says which sizes it can send** (`layers` with `screen_start` and `camera_start`), and
  only then does the offer ask for them. A browser takes an offer for several as asked to send them,
  so an older client would have sent sizes nobody told apart.
- **The sender is told what is looked at** (`layers_wanted`) and makes nothing else. With one viewer,
  or all alike, a share costs its sharer what it did.
- **The viewer is told what they get** (`layer_shown`), which also says that there is a choice.
- **There is no `auto` on the wire.** Leaving `layer` out is the same as `h`: what fits a place and a
  line is the client's to know, and what arrives the server's. "Automatic" is a choice at the tile.
- **The fallback is one for the whole connection**, not one per picture: loss and waiting are the
  line's, and all pictures come over it. It goes by the packets lost and the way there and back. The
  web client first took the loss from the browser's streams; that is also the loss on the way from
  everyone else to the server, and one person's bad line made everybody's pictures small. Now the
  server says it (`line`).
- **A capture is named or it is not.** The library takes packets with and without a `rid` on one line
  where the answer had no `a=simulcast`. A client that sent both in turn moved, and told, every viewer
  a thousand times in a thousand packets. The first packet now says which it is.
- **VP8's counts are kept per viewer** in `layers::Vp8Counts`, not in `TrackOut` itself.
- **The native client sends two sizes**, as an encoder on the processor for a third would cost more
  than it gives.
- **A small size makes way on a short uplink**, which was not foreseen: Chromium gives up the large
  one first.

Measured on 2026-12-27 on a machine with four cores at 2.1 GHz that did other work besides, all of it
on that one machine (`node e2e/simulcast.mjs --measure`; the time is the encoders' for one picture in
all its sizes, VP8 on the processor):

| What is sent | `l` | `m` | `h` | Time for a picture |
|---|---|---|---|---|
| Camera, all look large | | | 720 lines, 1137 kbit/s | 6.0 ms |
| Camera, one looks small | 140 kbit/s | | 1196 kbit/s | 6.8 ms |
| Camera, all three sizes | 139 kbit/s | 388 kbit/s | 764 kbit/s | 8.1 ms |
| Screen of text, all look large | | | 1080 lines, 26 pictures a second, 884 kbit/s | 27 ms |
| Screen of text, one looks small | 15 a second, 237 kbit/s | | 28 a second, 932 kbit/s | 20 ms (`l` alone 7.5 ms) |

From the wish for another size to its first picture, the middle of six and the longest: a camera 98 ms
(111) to the large one and 136 ms (182) to the small one, a screen 162 ms (345) and 125 ms (146). On a
line cut to 720 kbit/s it took 6 to 7 s until the small screen was there, most of it the time the
line is given to show that it is short; 25 to 28 s after the line was good again the large one was back.

The voice thread of the server, for one camera in packets of 1150 bytes at 30 pictures a second
(`cargo test --release -p schatter-server --lib many_viewers -- --ignored --nocapture`):

| | 50 viewers | 100 viewers |
|---|---|---|
| One size, as before | 5.2 % of a core, 72 Mbit/s out | 16.6 %, 143 Mbit/s |
| Three sizes, all look large | 5.3 %, 72 Mbit/s | 15.0 %, 143 Mbit/s |
| Three sizes, two of three look small | 3.7 %, 34 Mbit/s | 10.7 %, 68 Mbit/s |
| Three sizes, all look small | 2.7 %, 14 Mbit/s | 9.5 %, 29 Mbit/s |

The web client that watches eight cameras (`node e2e/perf.mjs --cameras`, headless, drawn and decoded
by the processor): 12 % of a core with their stills, 21 % with one live, 29 % with all eight live in
the size of their tiles and 25 % with all eight in 720 lines; the two last are within what a run
differs from the next. What the sizes save here is memory (345 against 480 MB) and the line.

## 11. Build order

Each phase ends in something deployable and useful by itself, like the roadmap's steps.
Sizes are relative: S ≈ a focused session, M ≈ several, L ≈ a project of its own.

| # | Phase | Contains | Size | Needs |
|---|---|---|:-:|---|
| 0 | Foundations | §2.1–2.6: migrations, features, `meta`/v2, `act` + audit log, audiences (pass-through), `--trust-proxy`, former members, leave | M | — |
| 1 | Moderation | §3 complete, plus message deletion (§4.2) | M | 0 |
| 2 | Message actions | §4.1 edit, §4.3 replies + jump, §4.4 reactions + picker, §4.5 formatting | M | 0 |
| 3 | Read state, mentions, in-app notifications | §5.1–5.3, §5.4 first half | M | 0 |
| 4 | Files and images | §6 | L | 0 |
| 5 | Channel permissions | §7, groups, rename/topic/reorder | M | 0, 1 |
| 6 | Direct messages | §8 | M | 0, 3; 5 for the audience machinery |
| 7 | Camera | §9: one layer, click to watch, stills | M | — |
| 8 | Simulcast for cameras and screens, client fallback, then server estimate | §10 | L | 7, simulcast spike |
| 9 | Web Push — later than step 2 ([decision 1](#decisions)) | §5.4 second half | M | 3 |

Why this order: 1 first because the public instance cannot remove anyone today. 2 and 3 are
what people miss in every conversation. 4 is the largest single piece of daily value but also
the largest new attack surface, so it comes after the moderation tools that clean up after it.
5 before 6 because DMs are the first channels not everyone may see. Voice work (7, 8) is
independent of all text work and can run in parallel if there are two streams of work.

The simulcast spike (§10.4) had no dependencies and decided the shape of 8.

## 12. Testing

The existing pattern holds: `server/tests/protocol.rs` drives real WebSocket clients against a
real server; `e2e/smoke.mjs` drives Chromium. Per phase:

- **Protocol tests** for every new frame: the happy path, wrong signature, wrong author, wrong
  role, target above actor, rate limit, oversized input, replayed `id`.
- **Migration test:** a fixture database written by the *current* release (checked in) is
  opened by the new binary; every row survives; then the *old* binary refuses the migrated file
  and opens the `pre-v{n}` copy (the rollback of §2.1).
- **Audience tests** (phase 5 on): for every frame type, a session that must not receive it is
  connected and asserted to stay silent. One table-driven test over all `ServerMsg` variants so
  a future variant cannot be forgotten — the test fails on an unlisted variant.
- **File serving:** assert the full header set of §6.5 on every response class; upload an HTML
  file, an SVG and a polyglot (GIF header + script) and assert `attachment`, `nosniff`, the
  sandbox CSP; a download with another user's key, an expired key, a hash the user cannot see.
- **Fuzz:** `meta` and `act` parsers with mutated input (the voice engine's SDP fuzzing is the
  model); the emoji validator against the full `emoji-test.txt` (every real emoji accepted).
- **Voice:** the mutated-offer test gains simulcast offers; a layer switch test with synthetic
  RTP asserting continuous sequence numbers, timestamps and VP8 picture ids.
- **Browser test additions:** edit and delete seen by a second user; a reaction; an image
  upload rendered for a second user and verified; a mention producing a badge; a private
  channel invisible to a third user; a DM; a kicked user being disconnected; camera tiles for
  three participants showing stills, one clicked to live video and back.

## 13. Running it: what changes for the operator

For whoever runs an instance, including the hosted one (`box/schatter` in the infrastructure
repo):

- **Reverse proxy:** uploads go through nginx. `client_max_body_size` must be at least
  `--max-upload-mb` (nginx default: 1 MB — uploads would fail with 413), and
  `proxy_request_buffering off` keeps large uploads off the proxy's disk. A change on the box,
  i.e. an operator cell.
- **`--trust-proxy`** on, or address-based throttles and the 24 h address block do nothing
  behind the proxy.
- **Backups:** the database copy no longer contains everything. `data/files/` must be backed
  up too (immutable files: `rsync` or hard-link snapshots are enough). The hosted instance's
  `backup.sh` and restore cell need a second step from phase 4 on.
- **Disk:** `--storage-quota-gb` exists because the box is at 90 % (2026-10-29). Pick it
  deliberately before enabling uploads.
- **Deploys:** each phase migrates the schema on first start. The previous binary refuses the
  migrated database, so `schatter-rollback` has to put `schatter.db.pre-v{n}` back in the place
  of `schatter.db` before it starts that binary. What was written since the deploy is lost, so
  decide within minutes, not days.
- **New flags:** `--trust-proxy`, `--max-joins-per-hour`, `--reset-owner`, `--max-upload-mb`,
  `--storage-quota-gb`, `--upload-daily-mb`, `--no-uploads`, `--camera-max-mbit`,
  `--max-video-publishers`, `--web-push`. All with environment equivalents, as today.
- **README:** "One SQLite file for data" becomes "one data directory"; the feature list grows;
  if Web Push is built, "no third party involved anywhere" gets its one honest exception.

## 14. Not in step 2

Things people will ask for, and why they wait. None is blocked by anything decided here.

| | Why not now |
|---|---|
| Threads | Replies cover most of it; threads are a second navigation model. |
| Search | SQLite FTS5 would do it in a day; it dies with E2EE (step 4), so it should be designed with that in view. |
| Pinned messages, typing indicators, presence status (away/busy) | Small; not on the roadmap line. |
| Link previews | The server fetching URLs is SSRF and phones home; the client fetching them leaks every member's address to the linked site. Possibly never. |
| Custom emoji, stickers, avatars | Upload features with their own moderation questions; avatars are the cheap one once §6 exists. |
| Group DMs, calls in DMs | Group DMs need membership management; calls need ringing. The `dm` channel kind leaves room for both. |
| Channel categories, slow mode | Organisation at a scale the target servers do not have yet. |
| Report flow, auto-moderation | Needs moderators to see reported content, including DMs; a policy question first. |
| File retention policy (auto-delete old uploads) | Useful on small disks; add when the quota is first hit in practice. |
| Diff-based resync, member list paging | The named ceilings of §2.5; matter beyond ~1 000 online. |

## Decisions

Taken by the operator on 2026-11-16.

1. **Web Push (§5.4): not in step 2.** In-app notifications only (phase 3). Phase 9 stays
   specified and is decided again with step 3's apps, where background delivery has to be
   solved anyway.
   **Replaced on 2027-01-01: build it**, off by default and opted into twice, by the operator
   (`--web-push`) and by each person for each browser. The push service may learn that a browser
   was sent a ping and when, never any content. There will be no iPhone app for now, so the web
   app added to an iPhone's Home Screen is to get these notifications too.
2. **Edit history (§4.1): none kept.** Latest text plus the "edited" mark and time.
3. **Admins see every channel (§7.1): yes, and the interface says so.**
4. **Authority and audiences (§3.1, §7.3): fixed ladder owner > admin > mod > member, plus
   groups for audiences.** No custom roles, no permission matrix.
5. **Markdown subset: yes, with phase 2.** Bold, italic, inline code, code blocks, spoilers,
   quotes — rendered by the client, signature unaffected, old clients show the raw characters.
6. **Upload defaults (§6.6): 25 MB per file, 5 GB total, 500 MB per user per day.** The hosted
   instance's quota is still to be chosen against its disk (§13).
7. **Cameras (§9): nothing plays by itself.** A tile is the avatar, or a still refreshed every
   30 s while the camera is on; live video on click. Consequence: camera ships with one layer
   and no longer depends on simulcast (§9.2, §11).

---

## Reference

### Signed payloads

All are UTF-8, newline-separated, with a versioned prefix; the last field may contain
newlines, no other field can.

| Prefix | Fields after `{server_id}` | Signed by |
|---|---|---|
| `schatter-msg-v1` *(exists)* | channel, msg_id, ts, content | author |
| `schatter-msg-v2` | channel, msg_id, ts, meta, content | author |
| `schatter-edit-v1` | channel, msg_id, ts, meta, content | author |
| `schatter-del-v1` | channel, msg_id, ts | author or moderator |
| `schatter-react-v1` | channel, msg_id, ts, `+`/`-`, emoji | reactor |
| `schatter-act-v1` | act_id, ts, act | actor |

### Frames

Client → server (new):

| Frame | Fields | Phase |
|---|---|:-:|
| `act` | `id, ts, act, sig` | 0 |
| `members_get` | `ids` | 0 |
| `send` *(extended)* | `+ meta?` | 0 |
| `delete` | `channel, id, ts, sig` | 1 |
| `invite_list`, `audit_get {before?, limit?}`, `bans_get` | | 1 |
| `edit` | `channel, id, ts, meta, content, sig` | 2 |
| `react` | `channel, id, emoji, on, ts, sig` | 2 |
| `reactions_get` | `id` | 2 |
| `messages_get` | `channel, ids` | 2 |
| `history` *(extended)* | `+ after?, around?` | 2 |
| `read` | `channel, seq` | 3 |
| `notify_set` | `scope, level` | 3 |
| `file_begin` | `id, size, sha256` | 4 |
| `acl_get` | `channel` | 5 |
| `block` | `user, on` | 6 |
| `dm_policy` | `allow: everyone \| nobody` | 6 |
| `camera_start`, `camera_stop` | | 7 |
| `camera_start`, `screen_start` *(extended)* | `+ layers?` | 8 |
| `camera_snap` | `data` (base64 JPEG) | 7 |
| `watch` | `user, kind, on`; `+ layer?` | 7, 8 |
| `push_subscribe`, `push_unsubscribe` | `endpoint, p256dh, auth` | 9 |

Server → client (new):

| Frame | Fields | Phase |
|---|---|:-:|
| `challenge`, `ready` *(extended)* | `server.features, server.limits`; `ready`: `+ groups, dms, prefs, file_key`; channels `+ read_seq, mentions, can, topic` | 0–6 |
| `members` | `members: [{id, name, gone?}]` | 0 |
| `acted` | `id` (acknowledges an `act`) | 0 |
| `deleted` | `channel, id, by, ts, sig` | 1 |
| `purged` | `user, since_seq` | 1 |
| `invites`, `audit`, `bans` | lists | 1 |
| `edited` | `channel, id, content, meta, edit: {ts, sig}` | 2 |
| `reaction` | `channel, id, user, emoji, on, ts, sig` | 2 |
| `reactions` | `id, items` | 2 |
| `messages` | `channel, messages, gone` | 2 |
| `read` | `channel, seq` (echo to own sessions) | 3 |
| `file_ticket` | `id, url, expires` | 4 |
| `acl` | `channel, lists` | 5 |
| `voice_state` *(extended)* | `+ camera, camera_viewers, gagged` | 1, 7 |
| `camera_snap` | `user, data` | 7 |
| `camera_codecs` | `accepts` | 7 |
| `layers_wanted` | `kind, layers` | 8 |
| `layer_shown` | `user, kind, layer, layers` | 8 |
| `line` | `lost` | 8 |

`Message` gains `meta?`, `edit?: {ts, sig}`, `reactions?: [{e, n, me}]`.
New error codes: `kicked`, `banned`, `timed_out`, `quota`, `too_large`, `blocked` (shown to
the sender as "cannot be delivered"), `unsupported`.

### Actions

`act.k` and its fields. Authority per §3.1 and §7.

| `k` | Fields |
|---|---|
| `leave` | |
| `timeout` | `user, until, reason?` |
| `kick` | `user, reason?` |
| `ban` / `unban` | `user, until?, reason?, purge?, block_addr?` / `user` |
| `role` | `user, role` |
| `voice_mute` / `voice_kick` | `user, on` / `user` |
| `invite_create` / `invite_revoke` | `max_uses?, expires_in?` / `code` |
| `channel_create` / `channel_update` / `channel_delete` | `name, kind` / `id, name?, topic?, position?` / `id` |
| `acl_set` | `channel, perm, subjects \| null` |
| `group_create` / `group_update` / `group_delete` / `group_member` | `name, color?` / `id, name?, color?` / `id` / `group, user, on` |
| `server_update` | `name?, invites_by?` |

### Schema (migrations 2…)

```sql
-- phase 0
ALTER TABLE users    ADD COLUMN status      TEXT NOT NULL DEFAULT 'member';
ALTER TABLE users    ADD COLUMN invite      TEXT;
ALTER TABLE messages ADD COLUMN meta        TEXT;
CREATE TABLE audit_log (
    seq   INTEGER PRIMARY KEY AUTOINCREMENT,
    id    TEXT NOT NULL UNIQUE,
    actor TEXT NOT NULL,
    ts    INTEGER NOT NULL,
    at    INTEGER NOT NULL,
    act   TEXT NOT NULL,
    sig   TEXT              -- NULL: unsigned legacy frame
);

-- phase 1
ALTER TABLE users    ADD COLUMN muted_until INTEGER;
ALTER TABLE messages ADD COLUMN del_by      TEXT;
ALTER TABLE messages ADD COLUMN del_ts      INTEGER;
ALTER TABLE messages ADD COLUMN del_sig     TEXT;
CREATE TABLE bans (
    user TEXT PRIMARY KEY, banned_by TEXT NOT NULL, at INTEGER NOT NULL,
    until INTEGER, reason TEXT
) WITHOUT ROWID;

-- phase 2
ALTER TABLE messages ADD COLUMN edit_ts     INTEGER;
ALTER TABLE messages ADD COLUMN edit_sig    TEXT;
ALTER TABLE messages ADD COLUMN reply_to    TEXT;
CREATE TABLE reactions (
    msg_id TEXT NOT NULL, user TEXT NOT NULL, emoji TEXT NOT NULL,
    ts INTEGER NOT NULL, sig TEXT NOT NULL,
    PRIMARY KEY (msg_id, user, emoji)
) WITHOUT ROWID;

-- phase 3
ALTER TABLE messages ADD COLUMN mention_all INTEGER NOT NULL DEFAULT 0;
CREATE TABLE read_state   (user TEXT, channel TEXT, seq INTEGER NOT NULL,
                           PRIMARY KEY (user, channel)) WITHOUT ROWID;
CREATE TABLE mentions     (user TEXT, channel TEXT, seq INTEGER,
                           PRIMARY KEY (user, channel, seq)) WITHOUT ROWID;
CREATE TABLE notify_prefs (user TEXT, scope TEXT, level TEXT NOT NULL,
                           PRIMARY KEY (user, scope)) WITHOUT ROWID;

-- phase 4
CREATE TABLE blobs (
    hash TEXT PRIMARY KEY, size INTEGER NOT NULL, mime TEXT NOT NULL,
    uploader TEXT NOT NULL, at INTEGER NOT NULL
) WITHOUT ROWID;
CREATE INDEX blobs_by_uploader ON blobs (uploader, at);
CREATE TABLE message_files (hash TEXT, msg_id TEXT,
                            PRIMARY KEY (hash, msg_id)) WITHOUT ROWID;
CREATE INDEX message_files_by_msg ON message_files (msg_id);

-- phase 5
ALTER TABLE channels ADD COLUMN topic TEXT NOT NULL DEFAULT '';
CREATE TABLE groups        (id TEXT PRIMARY KEY, name TEXT NOT NULL, color TEXT) WITHOUT ROWID;
CREATE TABLE group_members (grp TEXT, user TEXT, PRIMARY KEY (grp, user)) WITHOUT ROWID;
CREATE TABLE channel_acl   (channel TEXT, perm TEXT, subject TEXT,
                            PRIMARY KEY (channel, perm, subject)) WITHOUT ROWID;

-- phase 6   (channels.kind gains the value 'dm')
CREATE TABLE dm_members (channel TEXT, user TEXT, PRIMARY KEY (channel, user)) WITHOUT ROWID;
CREATE INDEX dm_by_user ON dm_members (user);
CREATE TABLE blocks     (user TEXT, blocked TEXT, PRIMARY KEY (user, blocked)) WITHOUT ROWID;
ALTER TABLE users ADD COLUMN dm_policy TEXT NOT NULL DEFAULT 'everyone';

-- phase 9
CREATE TABLE push_subs (endpoint TEXT PRIMARY KEY, user TEXT NOT NULL, p256dh TEXT NOT NULL,
                        auth TEXT NOT NULL);
CREATE INDEX push_subs_by_user ON push_subs (user);
```

### Limits

| | Value | Where |
|---|---|---|
| `meta`, `act` | 4 096 bytes each | §2.3, §2.4 |
| Mentions per message | 20 | §5.2 |
| Attachments per message | 10 | §6.3 |
| Thumbnail | 480 px, 64 KB | §6.4 |
| Upload: file / total / per user per day | 25 MB / 5 GB / 500 MB (flags) | §6.6 |
| Upload ticket | 10 min, single use | §6.2 |
| Unattached upload kept | 24 h | §6.2 |
| Distinct emoji per message | 20 | §4.4 |
| Reactions | 20 per 10 s per connection | §4.4 |
| `messages_get` | 50 ids | §4.3 |
| Timeout | ≤ 28 days | §3.2 |
| New identities | 3 per address per hour; `--max-joins-per-hour` 30 | §3.3 |
| New DM peers | 5 per 10 min | §8.3 |
| Topic | 200 chars | §7.5 |
| Camera upstream / publishers per channel | 2.5 Mbit/s / 16 (flags) | §9.1 |
| Camera still | 320 a side, 32 KiB, three and then one per 20 s, per member | §9.1 |
| Screens and cameras one person watches | 9 | §9.4 |
| A size of a picture | `l` a quarter, `m` half of what the picture may take, at least 64 kB/s; all together what it may | §10.5 |
| Changes of size for one viewer | one a second; whole pictures for them after 2, 4, 8 s | §10.5 |
| Web Push | 1 per 30 s per user, coalesced | §5.4 |
