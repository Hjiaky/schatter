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
| `address_identity` | `Address::parse`, `Identity::import`, `Identity::from_secret_hex` |
| `ephemeral_files` | `ephemeral::files`, `Incoming::take`, `ephemeral::fresh` |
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

Without nightly, `cargo build --release` (stable) still checks that the
targets compile against the current core.
