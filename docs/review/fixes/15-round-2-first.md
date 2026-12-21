# fix-15: the six of round 2 to fix first

Branch `claude/festive-tesla-1t8e9n`. The findings are in
`docs/review/2026-12-15/findings.md`, the order in `SUMMARY.md` (group A).
Nothing here changes the protocol.

| ID | Status | What was done | Test |
|---|---|---|---|
| R2-29-1 | fixed | `serde_json` 1.0.157 in all six locks (`--precise`; in `native/` that also swaps its `ryu` for `zmij`, nothing else moved). | `core/tests/damaged.rs` `r2_29_a_value_that_asks_to_be_read_again_is_not_followed_down`, `core/tests/hostile.rs` `r2_29_a_first_frame_that_nests_without_end_ends_the_connection_only`. The first was seen to abort before the bump ("has overflowed its stack") with a frame of 11 kB on a 2 MiB stack. |
| R2-04-1 | fixed | `CHANNEL_COLUMNS` counts unread `@everyone` with `INDEXED BY messages_mention_all`. | `db::tests::unread_messages_are_not_walked_to_count_who_pinged_everyone`. Seen to fail before: 25 096 steps with 5000 unread messages, 96 with one. |
| R2-13-1 | fixed | `Frame::fits` covers `deleted` (`channel`, `id`, `by`, `sig` at most an id's length); `State` keeps a removal without a name when the name is no id. The message goes either way. | `core/tests/hostile.rs` `fix07::r2_13_who_took_a_message_out_is_kept_only_as_long_as_a_key` (seen to fail without the change in `state.rs`); `within_bounds` in `damaged.rs` now looks at every removal, and `too_large()` has two `deleted` lines. |
| R2-19-1 | fixed | `Pictures::want_at`: nothing drawn within `PICTURE_KEPT` (5 s) is let go of to make room; the picture without room shows its placeholder and is not fetched. Main's cache is otherwise as it was (fix-08's version of this was lost in merge `6f09ba4`, and main had gone another way since). | `ui::tests::r2_19_one_drawing_does_not_push_its_own_pictures_out`. Not run against the code from before. |
| R2-33-1, R2-33-3 | fixed | `Server::bind`: a lock on `schatter.lock` before the database is opened; no start on a database with no server key next to stored files; `Store::sweep` removes nothing when more than 16 files and more than half of what is stored are named by no blob (`Swept::NotOurs`). README: "Back up and restore". | `protocol.rs` `an_empty_database_beside_uploads_starts_no_server`; `files::tests::the_sweep_leaves_files_of_another_database`. |
| R2-18-1 | fixed | Native reads WebM itself (`sounds.rs` `webm`: Opus and Vorbis), hands on only `fmt `, `fact` and `data` of a WAV (`plain_wav`), and offers a file to neither of symphonia's two readers (`probe`). An ID3v2 tag is stepped over here. The server refuses a WebM that is not a tree of elements that fit, and a WAV whose chunks before the samples do not (`media::webm_sound_fits`, `wav_sound_fits`). | Native: `sounds::tests::r2_18_a_webm_that_claims_a_terabyte_is_refused_and_nothing_aborts` (seen to abort before: "memory allocation of 1099511627776 bytes failed"), `r2_18_an_honest_webm_still_plays`, `r2_18_laced_blocks_are_taken_apart_within_what_is_there`, `r2_18_of_a_wav_only_its_format_and_samples_are_handed_on`. Server: `media::tests::a_webm_sound_is_elements_that_fit_inside_each_other`, `a_wav_sound_is_chunks_that_fit`, `protocol.rs` `a_sound_that_states_more_than_it_holds_is_refused`. |

## What changed for tests that were there

- `server/tests/protocol.rs`: six tests started a second server in the data
  directory of one still running. They now stop the first (`serving`,
  `stop`): a directory is one server's.

## Left open

- **R2-29-1:** `ServerInfo.desktop` and `native` are still read as any JSON
  (`serde_json::Value`). The bump ends the abort; typing them as structs
  would end the dependence on it.
- **R2-33-2:** there is no `schatter --backup`; the README says how to copy a
  data directory instead.
- **R2-04-7:** `--reset-owner` still opens (and so migrates) the database
  beside a running server, and does not take the lock: it is meant to work
  while the server runs.
- **R2-04-8:** nothing pins the planner's other choices (`PRAGMA optimize`,
  a plan test over every statement).
- **R2-18-1, clients from before this:** the server's check keeps the two
  files of the finding, and files like them, from being handed out. It is
  not a proof about symphonia's Matroska reader, which also looks for the
  next element it knows when it meets bytes that start none. A WebM in
  another codec than Opus or Vorbis (FLAC, MP3, AAC, PCM in Matroska) no
  longer plays in the native client; a browser plays none of them either.
- **R2-18-1, other files:** an MP3, Ogg or FLAC is still read by symphonia.
  Nothing was found there; nothing was looked for beyond what the reviewer
  reported.
- **R2-19-1:** a member list of more than 400 faces shows placeholders for
  those beyond 400 for as long as it is drawn. The list is not windowed.
- A refused start on an empty database leaves that database with tables in
  it (opening migrates). It is refused again the next time.
