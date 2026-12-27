# Fuzz targets for the core (review 22)

Everything `core/` reads from a server, a network or a file, fuzzed with
libFuzzer through `cargo fuzz`. Its own crate with an empty `[workspace]`:
the repository's `cargo test --workspace` does not build it and needs no
nightly. The report is `docs/review/22-fuzz-core.md`.

| target | what it feeds |
|---|---|
| `frame_parse` | bytes as a server frame: `wire::Frame::parse`, the `mend`s, `State::apply` twice |
| `state_seq` | `State::apply` over up to 64 operations, one frame or a bulk of them; every bound of `state.rs` checked after each |
| `session_seq` | a whole `Session` over a real WebSocket on 127.0.0.1, with a script playing the server |
| `http_response` | `http::get` against a TCP server that writes the fuzzer's bytes in pieces |
| `address_identity` | `Address::parse`, `Identity::import`, `IdentityFile::read`, `Identity::from_secret_hex` |
| `ephemeral_files` | `ephemeral::files`, `Incoming::take`, `ephemeral::fresh` |
| `dm_open` | `dm::Conversation::open` and `open_file`, on any bytes and on honestly sealed ones, and `Pins::read` |
| `verify_sigs` | every function of `verify`, with arbitrary and with honestly signed fields |
| `voice_sdp` | `Voice` offers, answers, `receive` and `tick` (str0m) |

## Running

```sh
rustup toolchain install nightly
cargo install cargo-fuzz --locked
cd fuzz-core
cargo +nightly run --example seeds              # seeds for frame_parse, voice_sdp, address_identity
cargo +nightly fuzz build --fuzz-dir . -O
cargo +nightly fuzz run --fuzz-dir . -O state_seq -- -max_total_time=600
```

A check that has found its bug is switched off with `FUZZ_SKIP=name,…`
(see `src/lib.rs`), so that the fuzzer looks past it. `found/` holds the
minimised inputs of the findings; `examples/repro.rs` reproduces them
without libFuzzer:

```sh
cargo run --release --example repro -- log-bytes   # or: reactions, purged, twice
```

`found/verify_sigs-honest-invalid-fields-min` was the target's fault, not the
core's: an honest signature over fields the rules refuse (an empty channel, a
time nobody may name) does not verify, by design, and `verify_sigs` now asks
for a pass only where the fields are fit. Run it with
`cargo +nightly fuzz run --fuzz-dir . verify_sigs found/verify_sigs-honest-invalid-fields-min`.

Without nightly, `cargo build --release` (stable) still checks that the
targets compile against the current core.
