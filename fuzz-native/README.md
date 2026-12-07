# Fuzz targets for the native client's readers of files

What `native/` reads from files anyone can make, fuzzed with libFuzzer
through `cargo fuzz`: the containers of films and sounds in the chat, and the
LevelDB and IndexedDB folders the desktop app leaves. Its own crate with
an empty `[workspace]`, like `fuzz-core/`: `native/` is a program, not a
library, so the readers are taken in by path (`src/lib.rs`, with the
little of the program they lean on).

| target | what it feeds |
|---|---|
| `film_mp4` | bytes as an MP4 or QuickTime file: `film::mp4::read`, and what it promises of the index it gives |
| `film_mkv` | bytes as a Matroska or WebM file: `film::mkv::read`, the same |
| `film_sound` | bytes as a sound of the chat or a film in any container the player reads (MP4, Matroska, Ogg, WAV, FLAC, MPEG audio): `film::index::read`, the same |
| `leveldb_dir` | bytes cut into the files of a LevelDB folder (`CURRENT`, a manifest, two logs, two tables): `leveldb::read`; the bytes also as one Snappy block |
| `idb_dir` | the same as the IndexedDB of the desktop app: `idb::read` |

The decoders of what the containers hold, the sounds, the screens and the
pictures are attacked by `native/src/attack.rs` instead (ordinary tests,
`SCHATTER_ATTACK_SECS` long), which can use the whole program.

## Running

```sh
rustup toolchain install nightly
cargo install cargo-fuzz --locked
cd fuzz-native
cargo run --locked --example seeds        # the films, findings and folders of native/tests
cargo +nightly fuzz build --fuzz-dir . -O
cargo +nightly fuzz run --fuzz-dir . -O film_mp4 -- -max_total_time=600 \
    -rss_limit_mb=2048 -malloc_limit_mb=1024 -timeout=10 -max_len=262144
```

Without nightly, `cargo check --locked --all-targets` (stable) checks that
the targets compile against the readers as they are now.

What the targets found is kept as a file in `native/tests/findings/`, with a
test of the reader it broke (`native/src/film/tests.rs`); `examples/seeds.rs`
takes those in as seeds with the films. The first ten-minute runs found one:
an MP4 whose edit list put the first samples of raw sound below time zero.
