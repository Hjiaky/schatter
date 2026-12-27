# Fuzz targets for the server (review 21)

Everything the server parses from clients, fuzzed with libFuzzer through
`cargo fuzz`. Its own crate and its own workspace: the repository's
`cargo test --workspace` does not build it and needs no nightly.

| target | what it feeds | entry point |
|---|---|---|
| `session` | scripts of up to 40 frames from the owner and a member of a real in-process server: every `ClientMsg` and `Action`, valid in shape, hostile in value, signed correctly unless the script says not | WebSocket, `/ws` |
| `http` | HTTP requests built from parts (method, path, query, Range, X-Forwarded-For, any headers, body) against `web::router` of a real server, with a real uploaded and attached file and live upload tickets | `web::router` |
| `client_frame` | raw bytes as a text frame: `serde_json::from_str::<ClientMsg>` and `::<Action>` (with a serialize/parse round trip) | `proto::ClientMsg`, `proto::Action` |
| `media` | file heads: `media::{audio, probe, kind, inline}` | `media` |
| `layers` | packets of a video in several sizes: where a whole picture begins, and the counts rewritten when a viewer is moved to another size | `layers::{begins_whole_picture, Vp8Counts}` |
| `proto_strings` | the signed strings, `verify`, `screen_stream_{id,user}`, `dm_channel_id`, `base64url`, with properties | `schatter-proto` |
| `sdp` | SDP offers and answers, raw and as line edits of `server/tests/fixtures/chrome_offer.sdp`, through an `str0m::Rtc` built as `voice.rs` builds it | `str0m` as used by `voice.rs` |

## Running

```sh
rustup toolchain install nightly
cargo install cargo-fuzz --locked
python3 fuzz/seeds/make_seeds.py            # seeds for client_frame and media
cd fuzz
cargo +nightly fuzz build -O -a --sanitizer none
./run.sh session 3000 2                      # target, seconds, parallel jobs
./run.sh http 1800
```

`-a` keeps debug assertions (and overflow checks, as the server's release
profile does). `--sanitizer none`: the server has no `unsafe` of its own and
the targets look for panics, hangs and broken invariants, which need no
ASan; it is several times faster.

A crash is reproduced by running the binary on the file:

```sh
target/x86_64-unknown-linux-gnu/release/session artifacts/session/crash-…
SCHATTER_FUZZ_TRACE=1 target/…/session artifacts/session/crash-…   # with every frame sent and received
cargo +nightly fuzz tmin --sanitizer none session artifacts/session/crash-…
```

Line coverage: `cargo +nightly fuzz coverage --sanitizer none <target> corpus/<target>`
and `llvm-cov report` on `target/x86_64-unknown-linux-gnu/coverage/…/<target>`.

## How the server targets work

- **One server per process**, started on first input (`harness::Fixture`):
  claimed by an owner, joined by a member with an invite. Each input
  connects both afresh, sends its frames, and then a request that always
  fails naming itself (`file_begin` into a channel that does not exist) on
  each connection, and reads until that error: everything before it has
  then been dealt with. If an input took the member out (kick, ban,
  leave), the next one unbans them and lets them in again, or a new
  identity.
- **A shifted clock.** The budgets are token buckets on `Instant`; at
  thousands of frames a second from one member, nearly every input would
  wait for them. The server targets define `clock_gettime` themselves
  (`fake_monotonic_clock!`), adding an offset to the monotonic clocks that
  the harness raises by an hour before every input, so every budget is full
  again; nothing moves while an input runs. `CLOCK_REALTIME` is not touched.
  Side effect: timed waits in std (not used by the server) would wait the
  offset too, which is why the watchdog counts sleeps.
- **What counts as a finding:** any panic in any thread (libFuzzer's panic
  hook aborts even where tokio or the server would catch it, so a contained
  panic shows up as well), an input that takes more than 20 s (10 s for
  `http`), a frame from the server that is not JSON, an error longer than
  the server's limits (300 bytes of text, 64 of ref), an HTTP body that
  disagrees with its `Content-Length`, a 206 whose `Content-Range` does not.
- Not reproducible to the byte: the server's state carries over from input
  to input (messages, bans, channels), as it does for a real server.
