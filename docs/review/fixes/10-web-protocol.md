# fix-10: the web client and what a server sends

Branch `claude/fix-10-web-protocol`. Scope: the web client's handling of frames from a server
(R16-*, the web side of R11-*, R17-5, R14-3). Every fix has a test that fails without it; that was
checked by reverting each fix once (the whole set for the harness, and single-line mutants for the
main rules, see "How the tests were checked").

## Findings

| ID | Status | Commit | Test |
|---|---|---|---|
| R16-1 | fixed | `0961dc5` | `hostile.check.mjs`: "R16-1 a forged mention raises nothing", "R16-1 a channel that is not listed raises nothing"; `e2e/hostile.mjs` step 1 |
| R16-11 | fixed | `0961dc5` | "R16-11 a forged edit is not remembered or quoted", "R16-11 our signed edit is remembered"; `e2e/hostile.mjs` step 3 |
| R11-1 | fixed | `0961dc5` | "R11-1 history keeps only its own channel"; `e2e/hostile.mjs` step 4 |
| R16-2 | fixed (deletion must be signed) | `0961dc5` | "R16-2 an unsigned deletion leaves a signed message"; `e2e/hostile.mjs` step 2 |
| R16-15 | left open, documented (see below) | — | — |
| R11-3 (web) | fixed | `0961dc5` | "R11-3 a v1 message re-split at a newline is not taken" |
| R11-2 | fixed (one gap left, see below) | `d88017d` | `client/scripts/verify.check.mjs` |
| R11-4 | fixed (web) | `0961dc5` | "R11-4 a dismissed ephemeral message is not shown again" |
| R11-5 | fixed | `0961dc5` | "R11-5 an unreadable identity is kept aside, not overwritten" |
| R11-6 (web) | fixed | `d88017d`, `0961dc5` | `verify.check.mjs` (hex form); "R11-6 a nonce that is not 32 bytes of hex is no challenge" |
| R16-3 | fixed | `0961dc5` | "R16-3 a log holds at most LOG_MAX messages", "R16-3 one history frame is one page" |
| R16-4 | fixed | `0961dc5` | "R16-4 …" (four cases: damaged `dm_settings`, `features` as a string, a channel without a name, frames of the wrong shape) |
| R16-6 | fixed (partly, see below) | `0961dc5` | "R16-6 answers nobody asked for are not kept" |
| R16-7 | fixed | `0961dc5` | "R16-7 ready-then-close backs off" |
| R16-8 | fixed | `0961dc5` | "R16-8 a blocked person notifies nothing" |
| R16-9 | fixed | `deaf576` | `client/scripts/inbox.check.mjs`, the shared-list block |
| R16-10 | fixed | `0961dc5` | "R16-10 live reactions are held to 20 emoji of 64 characters", "R16-10 reaction counts from history are read" |
| R16-12 | fixed | `0961dc5` | "R16-12 __proto__ and constructor are no ids" |
| R16-13 | fixed | `0961dc5` | "R16-13 read positions of unknown channels are not kept" |
| R17-5 | fixed | `0961dc5` | "R17-5 a name the server would refuse is shown as the id" |
| R14-3 | fixed | `8cd0992` | `client/scripts/game.check.mjs`, the flood block |
| R16-5 | fixed | `0961dc5`, `13fba83` | `client/scripts/hostile.check.mjs` (22 cases) and `e2e/hostile.mjs` (4 steps) |
| R16-14 | fixed | `8499858` | `e2e/older.mjs`, last step: every feature left out in turn |

The case names in quotes are in `client/scripts/hostile.check.mjs`, which `pnpm --dir client test`
now runs. Each case runs on its own and names its finding.

### What changed, by finding

- **R16-4, R16-12, R11-3, R17-5: frames are read.** `client/src/lib/frames.ts` reads every frame
  before `handle` sees it: each field typed; user ids 64 lower-case hex, channel ids lower-case hex
  of at most 64 (what servers make: `random_hex::<12>` and the 24 digits of a conversation),
  message ids `proto::valid_id`; times in `0..=MAX_TIME_MS`; no line break in any field of a signed
  string but its last (`meta`, ids, `sig`); names (members, channels, groups, sounds, the server)
  held to `nameProblem`, the client's copy of the server's `clean_name`, at the lengths the server
  says, else shown as the short id; colours `#rrggbb` or none; every list capped. A frame that does
  not read is dropped whole; a list keeps what reads. `__proto__` and `constructor` can no longer be
  ids, so no `$state` record is keyed by them. Sidebar, chat and member list draw inside
  `<svelte:boundary>` (`App.svelte`): a throw while drawing shows "This part could not be shown"
  with "Try again", not a dead page.
- **R16-1, R16-8.** `onMessage` drops a message for a channel that is not listed, and checks the
  signature synchronously (as `onPoke` does) before anything leaves the log: no notification, no
  inbox entry and no mention count for what does not verify or what a blocked person wrote.
- **R16-11.** What is remembered of our own messages (`mine`) is written only after our signature
  is checked (in `runVerify` and `onMessage`, not in `toUi`), and an edit changes it only if it
  verifies against our own key. `reactedToMine` quotes a loaded message only once it is verified
  (checked on the spot if its check has not run), else what is remembered.
- **R11-1, R16-3.** `onHistory` drops every message whose `channel` is not the channel of the frame,
  as `core/src/state.rs` does, and takes one page (`HISTORY_PAGE`) of what is left, the end the view
  goes on from, marking the rest as more to fetch. A log holds `LOG_MAX` = 1000 messages: past it the
  end not being read goes and `more`/`moreAfter` is set; the buffer of live messages while a page
  loads is held to the same. Logs of at most `LOGS_MAX` = 24 channels are kept, the one used
  longest ago goes first.
- **R16-2 (decision).** The honest server always sends `deleted` with `by`, `ts` and the deleter's
  `sig`. The client now verifies `delete_payload` against `by`. A deletion that verifies removes the
  message as before. One that does not is not taken for a deletion of a signed message: a message
  that verified stays (with its inbox entries; a warning goes to the console), one that did not, or
  is not checked yet, still goes. I chose this over marking the message because it needs no new
  state in the UI and it is the conservative reading of the documented promise ("A deletion is
  signed … it cannot invent one"): a server can still withhold the message on the next load, which
  is documented. Whether `by` was allowed to delete is not judged (with access lists a plain member
  may manage messages, so rank says nothing on the client); any key's valid signature counts.
- **R16-15 (left open, by design).** `purged` stays honoured as the server's word: a purge is many
  deletions under one ban, which is a signed `act` in the audit log, and the frame names no act.
  Proposed Known-gaps wording below.
- **R11-2.** `client/src/lib/verify.ts` is the one check of a signature (re-exported by
  `identity.ts`, used by `seal.ts`): lower-case hex only, noble with `zip215: false` (canonical key
  and R, s below the order, key not of small order), R not of small order, and both key and R
  torsion-free. With both torsion-free, the cofactored equation noble checks holds exactly where
  dalek's cofactorless one does. Keys found clean are cached (at most 4096). One divergence is left:
  a key with a torsion component (never made from a seed) is refused by the web and can be taken by
  dalek with a crafted signature. See Known gaps below; the fix would be for the server to refuse
  such keys at login (V3 open question 2), which is not this session's scope.
- **R11-4.** An ephemeral message that went (dismissed, or ran out) is remembered by id until it
  could no longer count as fresh (`ts + ttl + 10 min`), at most 1000 ids; one handed out again in
  that time is not shown. Its time on screen now ends at `min(now + ttl, ts + ttl + 10 min)`, so one
  handed out late is shown for what is left. Ids, channel and author are held to their forms.
- **R11-5.** `loadIdentity` keeps an entry it cannot read under
  `schatter.identity.unreadable.<time>` before it writes a new identity, and the app tells the
  person in a dialog where it was kept. If storage refuses even that, nothing is overwritten and the
  session runs on a key it does not store.
- **R11-6 (web).** The server's nonce must be 64 lower-case hex (32 bytes, as the server makes it
  and as it holds the client's to); keys and signatures must be lower-case hex.
- **R16-6.** `members` names are taken only for ids we asked for, or for the peers of our
  conversations (the server names those unasked after `ready`, `dm_peer_names`), at most 10000;
  `presence`, `member_info` and `acl` only for what was asked (at most 64 open questions each);
  `audit` only when a page was asked for, at most 200 entries a frame; `member` adds at most
  100000 members; `invites` and `bans` at most 1000 each.
  Left: unasked `invites`/`bans` still replace the lists (bounded), and audit entries are still
  verified synchronously, now at most 200 per frame.
- **R16-7.** `failures` goes back to 0 only after a connection stayed `ready` for 30 s
  (`READY_STABLE_MS`). A server that lets the client in and drops it is retried with the growing
  waits of `retry.ts`, and given up on after `RETRY_LIMIT` rounds like an unreachable one.
- **R16-9.** Past 100 entries, the server with the most entries loses its oldest first.
- **R16-10.** Live reactions add no chip past `REACT_EMOJI` (20); emoji are at most 64 characters
  (frames.ts). History's reaction counts are read: `e` at most 64 characters, `n` a whole number,
  each emoji once, at most 20.
- **R16-13.** `read` frames for channels not in the list are ignored; `saveRead` writes only the
  listed channels. Removing a server forgets `schatter.read.*`, `schatter.mine.*`,
  `schatter.archived.*` (by address, and by id unless another entry is the same server), its pin
  and its `desktopNoticed` entry.
- **R14-3.** `GameThread.handle` keeps at most `QUEUE` = 256 inputs and table messages waiting, as
  the native host; past that they are dropped (a dropped message is a gap and stops the game, as
  there).
- **R16-5.** `client/scripts/hostile.check.mjs` loads the real `ServerConn` through Vite, proves a
  server key over a fake socket and then sends what no honest server sends (22 cases).
  `e2e/hostile.mjs` is verify-02's `hostile.mjs` turned into assertions, each forgery with a signed
  twin that must be used, so the test cannot pass on a path that does nothing.
- **R16-14.** `older.mjs` ends with a loop over the full list of features: the owner's page with
  everything listed (which must show every control the loop looks for), then with each feature
  left out in turn (which must show none of its controls and send none of its frames, `msg2`
  taking `reply`, `mention` and `files` with it). The two earlier rounds also look for the controls
  of `eph`, `cases`, `table_switch` and `cases_switch`.

### Also

- `client/scripts/retry.check.mjs` printed "ok" and never exited here (also on a clean tree): a
  `ServerConn` it made was not disposed and its case clock kept Node alive. It is disposed now.
- `e2e/smoke.mjs` and `e2e/older.mjs` failed on main too, at the first click on a guest in the
  member list (smoke: "a channel restricted to a group…", `member-<gus>`; older: "the card of a
  member"): since `7b21209` guests (role `member`) are folded away, and the tests never open the
  fold. Shown with main's client build (the guest's row is not drawn, only `members-guests`).
  fix-09 repairs that; this branch leaves the member locators alone. (A run here with the fold
  opened by hand in `e2e/common.mjs`, not committed, is reported under Check results.)

## Protocol and compatibility

No frame or signed string changed, and nothing the client sends changed. What the client now
refuses from a server, all of it outside what any server of this tree sends:

- channel ids other than lower-case hex of at most 64 characters, message ids other than
  `valid_id`, user ids and signatures in upper case, a server nonce other than 64 hex;
- `deleted` without a valid signature of `by` for a message that verified;
- `members` names nobody asked for (except conversation peers), and unasked `presence`,
  `member_info`, `acl`, `audit`;
- signatures `proto::verify` refuses (and those of keys with a torsion component, see above).

An older server from this tree makes the same id forms (`random_hex`), so older servers are not
affected.

## How the tests were checked

- `hostile.check.mjs` against the old `server.svelte.ts` and `identity.ts`: all 22 cases fail.
  Single-line mutants: dropping the signature check in `onMessage` fails R16-1; dropping the
  channel filter in `onHistory` fails R11-1; dropping the `ephGone` check fails R11-4; dropping the
  20-emoji rule in `applyReaction` fails R16-10.
- `verify.check.mjs` with noble's own check in place of the strict one: fails ("R with a part of
  small order refused"), and with the old `seal.ts` the checker case fails.
- `game.check.mjs` with the queue limit off: fails ("5000 waiting").
- `inbox.check.mjs` with the old `addEntry`: fails ("the quiet server keeps its entries").
- `e2e/hostile.mjs` against a build of the old client: fails at the first step (the forged
  "recovery key" and "ghost mention" notifications).
- `older.mjs`'s loop against a build where `has()` ignores the `msg2` rule: fails ("without msg2:
  offered message-reply, attach, mention-list, open-files").

## Check results

- `pnpm --dir client check`: 0 errors, 0 warnings; style, theme and i18n checks pass.
- `pnpm --dir client test`: every check passes, including the new `verify.check.mjs` and
  `hostile.check.mjs` (22 cases).
- `pnpm --dir client build`, `cargo build`: ok.
- `node e2e/hostile.mjs`: 4 of 4 steps pass (and fails at step 1 against main's client).
- `node e2e/smoke.mjs`: fails at the pre-existing `member-…` locator (see "Also"; fix-09). With
  the guests fold opened in `e2e/common.mjs` (local only, not committed) all 107 steps passed
  with this branch's client.
- `node e2e/older.mjs`: fails at the same pre-existing locator, after its first 5 steps pass
  (those include the controls added to its "gone" lists). The new last step was run on its own
  (the first two rounds cut out, against the same server and client): it passes for all 23
  features, and fails when `has()` ignores the `msg2` rule.
- No Rust, `core/`, `proto/` or `native/` changed: cargo fmt, clippy, cargo test and the native
  checks were not run.

## Doc changes needed

1. **ARCHITECTURE.md → Protocol v1 → Messages**, after "Clients verify signatures again on receipt,
   …": add
   > The web client acts on nothing a message says before its signature holds: a notification, an
   > entry behind the bell and a mention count come only from a message that verified, in a
   > channel the server listed, from someone not blocked. History is taken only for the channel it
   > was asked for (a message names its channel in what it signs), one page at a time, and what it
   > remembers of its own messages, and quotes back for a reaction, is what it signed.
2. **Same section, deletions**, after "A deletion is signed by whoever deletes (…)": add
   > The web client checks that signature against `by`; a deletion that does not hold does not
   > take back a message that verified. Who may delete is the server's call: the client does not
   > judge whether `by` was allowed to.
3. **Same section, the inbox paragraph**: replace "kept in browser storage, at most 100 entries,
   read back strictly" with
   > kept in browser storage, at most 100 entries (past that, the server with the most entries
   > loses its oldest, so that one server cannot push the others off), read back strictly
   and add at the end: "Removing a server forgets what the browser kept for it."
4. **Ephemeral messages**, the web-client bullet: replace "(an `eph` signed more than ten minutes
   ago plus its `ttl`, or more than ten minutes ahead, is dropped: a server cannot hand an old one
   out again later)" with
   > (an `eph` signed more than ten minutes ago plus its `ttl`, or more than ten minutes ahead, is
   > dropped; one that was dismissed or ran out is not shown again while it could still count as
   > fresh, and one handed out late is shown for what is left of its time: a server cannot hand
   > one out again)
5. **Handshake**: add "The client takes a server nonce of 32 bytes in lower-case hex only, as the
   server takes the client's."
6. **Tables**: where the web host's ends are compared with the native host's ("with the native
   host's ends but one"), the queue now matches: "256 inputs and messages wait for the game thread
   at most, and what comes past that is dropped, as at the native host."
7. **Security notes → Clients are not trusted**, or a new short section "The web client trusts no
   server" beside "The Rust core": state the web client's own bounds, as the native client's are
   listed: frames read by `client/src/lib/frames.ts` (ids in the server's forms, times in range, no
   line breaks in signed fields, names by the server's rules, colours `#rrggbb`); a channel log of
   1000 messages and 24 logs; one history page per frame; 20 reaction emoji of 64 characters;
   names of 10000 former members; 100000 members; 1000 dismissed ephemeral ids; 256 game inputs;
   a server that drops the client within 30 s of `ready` is retried with growing waits and given
   up on. Signatures are checked by the rule `proto::verify` uses (`client/src/lib/verify.ts`).
8. **CLAUDE.md → Checks**: add `node e2e/hostile.mjs   # the client against a server that lies;
   same needs`.
9. **docs/testing.md**: add to the list of client checks `verify.check.mjs` (signatures by the
   Rust rule, with the small-order, torsion and non-canonical vectors) and `hostile.check.mjs`
   (the connection against a server that lies, 22 cases); add `node e2e/hostile.mjs` (4 steps);
   `older.mjs` now has one more step (each feature left out of a full list in turn), so its count
   changes.
10. **Known gaps**, add:
    > The web client refuses a signature by a key that has a part of small order, which no key made
    > from a seed has; the Rust side (`verify_strict`) may take such a signature, and the server
    > lets such a key log in. A member with such a key would show as forged on the web and as
    > signed in the native client. The server could refuse these keys at login.

    > `purged` is the server's word: it removes what a member wrote after a point in every channel,
    > and names no signed action. The ban behind it is a signed `act` in the audit log, but the
    > client cannot tie the two together. Like withholding, it lets a server take back messages that
    > were shown as signed.

    > The web client takes any valid deletion signature as a deletion: who may delete a message is
    > decided by roles and access lists the client knows only from the server.
