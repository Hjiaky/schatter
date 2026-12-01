# Review 19: documentation vs code

Reviewed at `bef43a4` (main, "Merge pull request #89"). This is a review only: no code or document was changed except this report.

## 1. Scope

Documents checked, claim by claim, against the code:

- `docs/ARCHITECTURE.md`, all of it: Protocol v1, Tables, Cards and cases, Desktop, Voice, Screen sharing, the Rust core, the native client, Roles, Security notes, Clients are not trusted, Abuse resistance, Known gaps 1–24, Encryption, Roadmap.
- `docs/testing.md`, `README.md`, `CHANGELOG.md`, `native/README.md`, `CLAUDE.md`, and `docs/design/*.md`.

Method:

- A claim is anything checkable: a number, a limit, a frame name or field, a signed string, a rule, "the server does X", a command.
- Each claim was looked up in `server/`, `proto/`, `core/`, `native/`, `client/` and `desktop/`.
- Every repository path named in the documents was resolved against `git ls-files`.
- The project was searched for TODO, FIXME, XXX, HACK, `// known` and "gap" comments.
- The cheap commands under "Checks" were run.

Severity:

- **high**: the document claims a protection, check or bound that does not exist.
- **medium**: a wrong number or wrong behaviour.
- **low**: stale wording, a missing mention, or a dead reference.
- **info**: worth knowing, nothing wrong as such.

Most of what was checked is correct. The roughly 300 numbers in the documents mostly match the code, and §7 lists the main ones that were verified. The mismatches concentrate in three places:

- the latest feature work: the `regular` role, the earning rule for cases, and the web client's cases screen;
- the native client's pokes;
- the counts in `docs/testing.md` and the READMEs.

## 2. Findings

| ID | Sev | Doc | Code | In short |
|---|---|---|---|---|
| R19-1 | high | ARCHITECTURE.md:493-500 | server/src/app.rs:1573-1594, server/src/cases.rs:6-7 | Who earns cases: the doc says a group the owner names (no group means nobody). The code says role `regular` or above; the group plays no part. |
| R19-2 | high | ARCHITECTURE.md:1239-1243 | server/src/ws.rs:1495,1523; app.rs:1506-1523; ws.rs:1934-1959 | A timed-out member is not taken off tables and keeps receiving `table_data`. |
| R19-3 | high | ARCHITECTURE.md:795-797 | core/src/state.rs:455-465, core/src/wire.rs:862-863 | The core's "at most 64 kinds of reaction" holds only for live `reaction` frames, not for reactions that come with `message` or `history`. |
| R19-4 | medium | ARCHITECTURE.md:503-506, 1529-1532 | server/src/cases.rs:28-31,124 | `NEEDS_COMPANY` is `false`: time alone in voice counts. |
| R19-5 | medium | ARCHITECTURE.md:298, 1096-1123 | server/src/proto.rs:152-177; ws.rs:1886-1895 | There is a fifth role, `regular` ("Mitglied"), that moderators give and take. The doc never mentions it. |
| R19-6 | medium | ARCHITECTURE.md:1312-1313 | server/src/voice.rs:345-351 | New voice streams: one every 2 s after the first 32, not every 10 s. There is also a cap of 2048 in all. |
| R19-7 | medium | ARCHITECTURE.md:1476-1477 (gap 20) | native/src/ui/members.rs:333-371,572-590; native/src/ui.rs:169-186 | The native client shows and sends pokes; gap 20 says it does neither. |
| R19-8 | medium | ARCHITECTURE.md:1526-1528 (gap 24) | client/src/components/Collection.svelte; Sidebar.svelte:693; PersonCard.svelte:353 | The web client has a cases screen; gap 24 says "no screen yet". |
| R19-9 | medium | docs/testing.md:11-14 | client/package.json:11 | `pnpm --dir client test` runs 15 checks, not "the five". |
| R19-10 | medium | docs/testing.md:17 | e2e/smoke.mjs (111 `step(` calls; count printed at :2622) | The smoke test has 111 steps, not 86. |
| R19-11 | medium | README.md:113-139 | server/src/config.rs:134-135 | `--no-tables` / `SCHATTER_NO_TABLES` is missing from the configuration table. |
| R19-12 | medium | docs/design/desktop.md:34,48,51 | desktop/main.js:363-370,488,503; desktop/preload.js:4-30 | The desktop bridge: there is no `talk` key and no `talk-down`/`talk-up` event, and the preload exposes more than "exactly these". |
| R19-13 | medium | docs/design/desktop.md:100-101; desktop-plan.md:67 | desktop/main.js:449-465 | No `useSystemPicker`: the portal picks on Wayland, and the app's own menu elsewhere. |
| R19-14 | medium | native/README.md:175 | native/interop.mjs:376-807 | `interop.sh` makes 24 checks, not 20. |
| R19-15 | medium | README.md:221-225 | client/package.json:11; client/scripts/*.check.mjs | The README names 5 of the 15 client checks and says "three" import TypeScript; 14 do. |
| R19-16 | low | ARCHITECTURE.md:1305-1307 | server/src/voice.rs:1498-1501 | The track cap is 105–128 depending on the session, not a flat 128. |
| R19-17 | low | ARCHITECTURE.md:341-346 | server/src/config.rs:257; app.rs:485 | `--only-features native` is refused at start, though `native` is a feature the server lists. |
| R19-18 | low | ARCHITECTURE.md:136-138, 348-352, 466 | server/src/proto.rs:185-258,287-291 | The `server` object and `limits` have fields the doc does not name. |
| R19-19 | low | ARCHITECTURE.md:247 | server/src/ws.rs:2879-2882; ephemeral.rs:27 | The server's own ±10-minute clock check on `eph` is not mentioned; only the client's is. |
| R19-20 | low | ARCHITECTURE.md:302 | server/src/ws.rs:1366, 2118 | "`channel_create` with `view`" means the act kind, but reads like the refused legacy frame. |
| R19-21 | low | ARCHITECTURE.md:177 | proto/src/lib.rs:62-71 | `schatter-edit-v1` "same fields": it always uses the v2 layout, with `{meta}` present and empty when there is none. |
| R19-22 | low | ARCHITECTURE.md:1212-1213, 1282-1284 | server/src/ws.rs:1127-1135 | `members_get` is neither on the `reads` budget nor under the 1 MB-unread rule for lists. It is capped at 50 ids. |
| R19-23 | low | ARCHITECTURE.md:43-60 | server/src/tables.rs; limits.rs:24-33 | The component list lacks `tables.rs`, and the `limits.rs` line leaves out the timeouts. |
| R19-24 | low | ARCHITECTURE.md:621-623 | desktop/preload.js:4-30; main.js:476-477,579 | `setBackground`, `gpuEncoding` and `setGpuEncoding` are not listed. |
| R19-25 | low | ARCHITECTURE.md:624-626 | desktop/main.js:202,446-447 | Electron's `media` permission is granted without checking `mediaTypes`, so it covers the camera too. |
| R19-26 | low | ARCHITECTURE.md:650-653 | client/public/gate-worklet.js:28-29,145 | The 30 ms delay applies only with RNNoise; the loudness-only fallback delays 10 ms. |
| R19-27 | low | ARCHITECTURE.md:1101-1105 | server/src/ws.rs:900 | Moderators may also read `member_info`; the list leaves it out. |
| R19-28 | low | ARCHITECTURE.md:1398-1401 (gap 11) | server/src/app.rs:300,308-312 | The download key lasts 10 minutes past the last connection, not only "as long as they are connected". |
| R19-29 | low | ARCHITECTURE.md:1431-1434 (gap 15) | core/src/wire.rs:1195-1199; native/src/ui/dialogs.rs:820-834 | The core does not even read `next` from `audit`. Gap 15 puts the cause in the native client alone. |
| R19-30 | low | ARCHITECTURE.md:1370-1371 (gap 3) vs 1317-1319 | server/src/voice.rs | Gap 3 says "the engine is a single task"; the abuse section says "a thread … of its own". Same thing, two words for it. |
| R19-31 | low | ARCHITECTURE.md:1059-1068 | native/crates/audio/src/devices.rs:181,192,224,235,873 | The thread list leaves out `schatter-audio-drain`, `-capture`, `-card`, `-names` (and `-tone` in tests). |
| R19-32 | low | ARCHITECTURE.md:1069-1073 | native/src/net.rs:989-1002 | Past the 1024 updates there is a second queue of 256, `untold`, in which statuses and notices are dropped too, not only levels. |
| R19-33 | low | ARCHITECTURE.md:964-965 | native/src/share_sound.rs:23,170 | `pw-dump` (capped at 64 MB) is also run; native/README.md:57 does list it. |
| R19-34 | low | ARCHITECTURE.md:950,1059 (correct) | native/src/net.rs:573-574; native/src/stage.rs:38-39 | Two code comments say "one share is watched at a time"; the code (`MAX_WATCHED = 4`, ui.rs:406) and the doc say four. The comments are stale. |
| R19-35 | low | ARCHITECTURE.md:1004-1005 | native/crates/game/src/runtime.rs:23-26 | The doc says 20 M fuel ≈ 4 ms; the comment says pool's 2.5 M ≈ 10 ms, which would make 20 M ≈ 80 ms. One of the two is stale. |
| R19-36 | low | native/README.md:21 | native/src/{effects,offer,icon,main}.rs | The `src/` table lacks four files. |
| R19-37 | low | docs/testing.md:373 | client/src/lib/themes.ts:12-20 | "Each of the eight themes": there are nine (Oxblood). |
| R19-38 | low | docs/design/desktop.md:139,181 | server/src/desktop.rs:29-40 | The `/api/info` `desktop` shape is old (url strings, `linux_sha256`). |
| R19-39 | low | docs/design/files.md:302 | server/src/ws.rs:1336,3423 | `files_list` is capped at 2000 rows, not 5000. |
| R19-40 | low | docs/design/files.md:130 | server/src/lib.rs:286-300 | The hourly task exists; the doc says "none exists yet". |
| R19-41 | low | docs/design/files.md:32,401 | client/src/components/Lightbox.svelte:27-58; lib/zoom.ts | Zoom is listed as a non-goal / "not built"; it is built. |
| R19-42 | low | docs/design/games-proposal.md:3,7,47-48,250 | server/src/tables.rs; native/src/ui/dialogs.rs:2411-2414 | Status is "proposal on branch `pool-poc`", but games shipped. The native tables switch exists. A reference points to `ARCHITECTURE.md:440-476`; that section is now at :1144. |
| R19-43 | low | docs/design/identity.md:262,635 | client/src/lib/themes.ts | "The last three are the colourful ones": that was before Oxblood. |
| R19-44 | low | docs/design/desktop-plan.md (all), :24 | desktop/ | Every task is unchecked though built; "50 steps". |
| R19-45 | low | docs/design/everyday-completeness.md:24-27 | server/src/proto.rs:49-73 | "Built since" omits archive, eph, poke, table(s), voice_text, card, cases. |
| R19-46 | info | ARCHITECTURE.md:116-448 | server/src/proto.rs | Frame tags not named anywhere in the doc (see detail). |
| R19-47 | info | ARCHITECTURE.md | server/src/proto.rs:49-74 | Feature names never named as features: 14 of 24. |
| R19-48 | info | README.md:16-57 | CHANGELOG.md | "What it does today" omits games, cases, ephemeral messages and pokes. |
| R19-49 | info | docs/testing.md:404 | desktop/check.mjs:9 | The desktop check list omits flash, update, notify, fullscreen and words. |
| R19-50 | info | ARCHITECTURE.md:1081-1083 | native/src/net.rs:923; fetch.rs:21,23,150 | `picture_tx` is a third unbounded channel. In practice it is bounded by the fetcher (4 + 256). |
| R19-51 | info | native/README.md:131-132 | server/Cargo.toml:46 | "libc 0.2.180 or newer" for the server is not expressed in its manifest (`libc = "0.2"`). The lock holds 0.2.183. |

### Detail

**R19-1 (high): who earns cases.**
- The doc, :493-494: "The members of one group, which the owner names … no group, nobody." And :500: "A new server has cases on and no group."
- `App::cases_counting` (app.rs:1585-1593) keeps whoever has `m.role >= Role::Regular` and never reads the group.
- The module doc (cases.rs:6-7) says "Everyone with the role `regular` … groups play no part". The test at server/tests/protocol.rs:9476 says the same. Both came with commit 7b21209.
- So on a new server, every regular, mod, admin and owner earns, where the doc says nobody does.
- The `cases` action still takes, stores and audits `group` (ws.rs:2441-2470), `ready` still carries `cases_group` (ws.rs:543), and the web client still reads it (client/src/lib/cases.ts:118-121, server.svelte.ts:455). It is a setting that decides nothing (see §4).
- The Roles section (:1110-1113) also says the owner "names the group that earns them".
- Fix: rewrite "Who earns" and the Roles line. Then either remove `group` from the `cases` action, `ready` and the audit text, or document it as kept but without effect.

**R19-2 (high): timeouts and tables.**
- The doc says: "Every `table_join` and `table_send` asks the database whether the member may still see the channel and is not timed out; whoever cannot is taken off and told."
- What the code does:
  - `table_send` calls `active(me)?` (ws.rs:1523), which refuses with `timed_out` but leaves the seat. Only a failed `View` check takes the seat off (ws.rs:1547-1548).
  - `table_join` (ws.rs:1495) refuses, but does not take off a seat already held.
  - The timeout action (ws.rs:1934-1959) kicks from voice and does not touch tables.
  - `tables_reconcile` (app.rs:1506-1523) checks `View` only.
- So a timed-out member stays seated and keeps receiving every `table_data` until they leave or lose `View`. No test in server/tests/protocol.rs covers a timeout at a table.
- The doc's "a timeout takes away … taking part" (:1287) holds for sending, not for being seated.
- Fix: either take the seats off on a timeout (in the timeout action and in `table_send`/`table_join`) and add a test, or correct the sentence and list it under Known gaps.

**R19-3 (high): reactions in the core.**
- `MAX_REACTIONS` (64) and `MAX_EMOJI` (64 bytes) are enforced only in `react()` (state.rs:455-465), which runs for a live `Frame::Reaction`.
- A message from `message`, `history` or `messages` keeps its `reactions: Vec<ReactionCount>` as the server sent it (wire.rs:862-863). It is stored as is (state.rs:269-279, 313-315, 431-438).
- So a hostile server can attach any number of reaction kinds, of any length, to each of the 2000 kept messages per channel, bounded only by the 16 MB frame. That goes against CLAUDE.md's "nothing a server … sends may … grow without end".
- No case in core/tests/hostile.rs covers it.
- Fix: cut to `MAX_REACTIONS` and drop over-long emoji in `insert`, and add a hostile test.

**R19-4 (medium): time alone counts.**
- The doc, :503-506: "at least one other member is in the same voice channel (`NEEDS_COMPANY`, one constant)".
- The code: `pub const NEEDS_COMPANY: bool = false;` (cases.rs:31, commit 1bf356f).
- Gap 24 (:1529-1532) says "Earning asks only that two members are in one voice channel". Now one idle connection alone earns, which widens the gap.
- Fix: correct both. Gap 24 should say that one idle connection in an empty channel earns four cases a day.

**R19-5 (medium): the role `regular`.**
- The doc's ladder is `owner > admin > mod > member` (:298, :1098).
- `Role` (proto.rs:152-160) is Member (a guest, folded away in the member list), Regular ("Mitglied"), Mod, Admin, Owner.
- Moderators give and take `regular` (ws.rs:1886-1895; test protocol.rs:988). Its only effect on the server is earning cases (app.rs:1592).
- The sentence at :1119-1121 ("A plain member whom a channel's list lets manage messages deletes those of other plain members") now also covers regulars versus guests (ws.rs:2691-2693).
- Fix: add the role to Roles and to "Who may see what".

**R19-6 (medium): new voice streams.**
- The code: `NEW_STREAMS_AT_ONCE = 32.0`, `NEW_STREAMS_PER_SECOND = 0.5`, `MAX_STREAMS = 2048`.
- "Every ten seconds" belongs to the voice-join budget (budget.rs:144), as the comment at voice.rs:347-348 says.
- Fix: "32 at once, then one every two seconds, 2048 in all".

**R19-7 (medium): gap 20 and pokes in the native client.**
- Gap 20's last sentence says the native client "does not show them or send any yet".
- It does both:
  - `poke_go` (members.rs:572-590) sends them;
  - the `pokes` state, ring and notification (ui.rs:169-186, 269-279) show them;
  - the doc's own queue list (:1075-1077) has "4 pokes shown … 8 drawn".
- Fix: drop the sentence. Keep "after a reload it would ring again" if it holds for the web client.

**R19-8 (medium): gap 24 and the web client's cases screen.**
- Gap 24 says "The web client has the connection's state and methods and no screen yet (the card and the pictures are a prototype on the specimen page)."
- `Collection.svelte` is a full dialog: the cases, a timer, opening, the shelf, wearing and dropping. It is reachable from the sidebar (Sidebar.svelte:693), the person card (PersonCard.svelte:353) and the pokes list (Pokes.svelte:38).
- Fix: remove the sentence. Keep "the native client shows none of it" (still true: no `skin`, `case_*` or `cases` use in native/src).

**R19-9 and R19-15 (medium): the client checks.**
- client/package.json:11 runs markup, names, files, desktop, gate, game, changelog, retry, floor, attention, copy, zoom, inbox, cases and look.
- testing.md says five. README.md:221-223 lists five, and :223-225 says three of them import TypeScript; all but gate.check.mjs do.

**R19-11 (medium): `--no-tables` in the README.**
- ARCHITECTURE.md:1276-1280 calls it one of the operator's switches, but README's table, the operator's reference, lacks it.
- All other flags, environment variables and defaults in README match config.rs. `--only-features` is hidden on purpose (config.rs:147).

**R19-12 (medium): the desktop bridge.**
- main.js holds only `{mute, deafen}` (:488), so a `talk` key is ignored. `onKey` gets `mute`, `deafen` or `leave` (:363-370, 503).
- preload.js exposes, besides the documented ones: `version`, `shareAudio`, `shareSources`, `sharePick`, `gpuEncoding`, `setGpuEncoding`, `canUpdate`, `update`, `restartToUpdate`, `onUpdateProgress`, `setBackground`.
- The architecture doc's own list (R19-24) is closer, but also misses three.

**R19-46 (info): frame tags never named in ARCHITECTURE.md.**
- Client to server: delete, invite_list, bans_get, audit_get, member_info, presence_get, active, set_avatar, sound_add, sound_update, sound_delete, sound_slots, set_icon, members_get, history, messages_get, edit, block, acl_get, notify_set, file_begin, file_cancel, files_list, set_name, voice_leave, screen_stop.
- Server to client: file_ticket, messages, edited, files, file_changed, reactions, dm_settings, acl, channel, invite, acted, members, deleted, purged, invites, bans, audit, member_info, presence, voice_closed.
- The doc says proto.rs is authoritative (:119), so this is not wrong. But "Protocol v1" documents only a third of the frames by name.
- Features never named as features: msg2, act, mod, edit, reply, react, read, mention, acl, dm, presence, avatar, sound, files.

## 3. Known gaps list audit

| # | Status | Note |
|---|---|---|
| 1 | still open | `ADDRESS_BLOCK` is 24 h, in memory (app.rs:179). |
| 2 | still open | `JOINS_PER_ADDRESS = 3` and `--max-joins-per-hour` (app.rs:181, 595). |
| 3 | still open | Wording: "a single task" vs "a thread of its own" (R19-30). |
| 4 | still open | |
| 5 | still open | `Db { conn: Mutex<Connection> }` (db.rs:22-23). |
| 6 | still open | Not re-measured. |
| 7 | still open | Not re-verified. |
| 8 | still open | |
| 9 | still open | |
| 10 | still open | The host is checked only when `public_host()` is set (ws.rs:399-406). |
| 11 | open, **understated** | The key lives 10 minutes past the last connection (`FILE_KEY_GRACE`, app.rs:300). Dropped at once on kick or ban (app.rs:863). |
| 12 | open | Measurements not re-done. The `skin`/`card` addition is noted in gap 24. |
| 13 | open | Not re-verified. The stream rate in the abuse section is wrong (R19-6). |
| 14 | open | Plausible from the schema; not re-verified. |
| 15 | open, **understated** | The native paging problem starts in the core: `Frame::Audit` has no `next` (core/src/wire.rs:1195-1199). Native keeps 5000 (dialogs.rs:822). The `--reset-owner` race is still there (ws.rs:479-484 refers to it). |
| 16 | open | Not re-verified. |
| 17 | open | |
| 18 | still open | Already describes the self-updating desktop app (0.1.11). |
| 19 | still open | |
| 20 | **partly closed** | The native client now shows and sends pokes (R19-7). The rest holds. |
| 21 | open, **understated** | 16 384 = 1024 × 16 is right. Add: a timed-out member keeps their seats and receives table data (R19-2). |
| 22 | still open | |
| 23 | still open | No `voice_text` handling in native/ or core/. |
| 24 | **partly stale, and understated** | Stale: "no screen yet" in the web client (R19-8). Wrong earning rule: two members (R19-4) and the group (R19-1). Understated: one idle connection alone now earns. The `cases_group` setting is stored, audited and sent, and decides nothing (§4). |

Ordering:
- The preamble (:1356-1359) says "the first four are about who gets in". Gaps 3 (a UDP flood) and 4 (a plaintext database) are not about who gets in.
- Either the sentence or the order is stale.
- There are stray blank lines between items 22, 23 and 24 (:1512, :1522); they do not break the list.

## 4. Undocumented gaps found in the code

There are no `TODO`, `FIXME`, `XXX` or `HACK` markers in server/, core/, proto/, native/, client/src, desktop/ or e2e/. The only "Known gaps" comment in code (server/src/ws.rs:484) refers to gap 15, which is listed.

There are no `unwrap`, `expect` or `panic!` calls on network data in non-test core or native code. The `unreachable!`s at native/src/net.rs:3437 and main.rs:179 are not reachable from data.

Gaps found by reading code, not in the Known gaps list:

1. **A timeout does not unseat** (R19-2). The server breaks its own documented rule, with no test.
2. **The core keeps unbounded reaction lists from history** (R19-3). It breaks CLAUDE.md's rule for the core, with no hostile test.
3. **`cases_group` is a dead setting** (R19-1). The owner can set it with a signed action, it is written to the audit log, and it is sent in every `ready`. It changes nothing. An admin reading the audit log ("let the group X earn cases", client/src/locales/en/dialogs.ts:199) is misled about who earns.
4. **`members_get` is outside the reads budget and the 1 MB-unread rule** (R19-22). It is bounded at 50 ids per request, but it is paid only from `requests`.
5. **`--only-features native` is refused** (R19-17), so `e2e/older.mjs` cannot simulate a server that lists `native`.

## 5. Command check results

| Command | Result |
|---|---|
| `cargo fmt --all --check` | pass (exit 0) |
| `cargo clippy --workspace --all-targets` | pass, 0 warnings |
| `pnpm --dir client check` | pass after `pnpm --dir client install --frozen-lockfile`. Output: 248 files with 0 errors, 0 warnings; style check over 49 files; theme check over 9 themes; i18n check over 977 texts in 2 languages. Without the install it fails with `svelte-check: not found`; neither CLAUDE.md nor testing.md says to install first. |
| `pnpm --dir client test` | pass; all 15 checks print ok |
| `cargo test --workspace`, `e2e/*.mjs`, the `native/` checks | not run (too costly for this review, and native needs system libraries) |

Every script and path named in docs/testing.md, README.md and native/README.md exists. The paths that do not resolve are runtime or external: `data/desktop/`, `target/release/schatter`, `client/dist`, `look.json`, `encoding.json`, `backup.sh`, `box/schatter`.

## 6. Open questions

1. R19-1: is the group for cases meant to come back (role **and** group), or should the `group` field go from the action, `ready` and the client?
2. R19-2: should a timeout take a member off tables, as the doc says, or only stop their sending, as the code does?
3. R19-35: which is right, 20 M fuel ≈ 4 ms (the doc and games-proposal.md) or 2.5 M ≈ 10 ms (the comment in runtime.rs)? This matters for gap 21's "about 4 ms".
4. Should "Protocol v1" name every frame tag and feature (R19-46/47), or stay a description with proto.rs as the reference? If the latter, it could say so explicitly for the frames it does not name.
5. Should CLAUDE.md's "Checks" mention `pnpm --dir client install` first, since a fresh clone fails `pnpm --dir client check`?

## 7. Verified correct (selection)

- **Handshake and signing.** The `challenge`, `auth` and `ready` fields match exactly (proto.rs:705-715, 1203-1236). All signed strings match proto/src/lib.rs. The legacy unsigned frames are refused (ws.rs:1366-1373).
- **Server limits.**
  - Frame ≈ 354 kB.
  - Timeouts: 10 s for headers, TLS and the first byte; 60 s idle; 120 s for a piece of an upload.
  - Protocol: HTTP/1.1 only, TLS 1.3 only. IPv6 counts as its /64.
  - Budgets: pokes 3 then 1/20 s; tables 20/10; table_bytes 32 kB/8 kB; relay 512 MB/256 kB/s; cases 20/0.5. At most 8 sessions per member.
  - Counts: 1000 blocks; 50/1000 invites; 500 channels; 250 groups; 50 groups per member; 50 per voice channel; 20 mentions; 250 B per row.
  - Defaults: text 5 MB a day; 10 000 bans.
  - Tables: 16 seats, 4 per member, 1024 per server, 4096 B.
  - Ephemeral: 192 kB pieces, 8 MB in all, 1 MB behind, 15 s, 30 s, 15 min, 2 transfers per member and 256 per server, ttl 10 s to a day.
  - Memory: 8 MB backlog, 1 MB before asks.
  - Voice: 640 kbit/s, 64 B per packet, 20 s to connect, 15 s to answer.
  - Start: the claim link lasts a day; the pre-migration copy is written as `.partial` and then renamed.
- **Cases** (apart from R19-1 and R19-4). Odds, `getrandom` with rejection sampling, 20 s tick, 30 min per case, 4 a day, 200 cases, 640 items, gifts 1–10, refusal codes, 1024 items in the client and the core, card limits.
- **Desktop download and updater.** Names, the version compare, 1 GiB, 30 s and 30 min, redirects refused, the hash taken again before running.
- **Core.** 16 MB frames, 512 kB SDP, 512 tracks, 70 s / 25 s, 150 000 / 1500 damaged inputs, 2000-message log, HTTP head 16 kB, tables.
- **Native.** The numbers in its section: reconnecting, the gate, mixer, fetch, decoders, pokes, games limits, ephemeral messages, threads (apart from R19-31).
- **Versions.** CHANGELOG 0.1.12 matches desktop/package.json; native 0.1.0; Rune pinned to one rev for all eight patches.
