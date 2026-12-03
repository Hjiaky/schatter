# fuzz-markup — review 23

Fuzz targets for the parsers of member-written text; the report is
`docs/review/23-fuzz-markup.md`. Nothing here is part of a build.

| | |
|---|---|
| `rust/` | cargo-fuzz target `markup_parse` on `native/src/ui/markup.rs`, compiled from its own file (`#[path]`); its own workspace, so `native/Cargo.lock` is untouched. `markup_diff` (the native tree as JSON, for the differential), `markup_slow` (timings of adversarial shapes), `tests/repro.rs` (plain reproductions). |
| `ts/` | fast-check harnesses on `client/src/lib/markup.ts` (with a jsdom render as `Rich.svelte` does and a reparse oracle), `copy.ts`, `look.ts`/`skin.ts`/`unbox.ts`/`themes.ts`, and `differential.mjs` (web against native). |
| `repro/ts.mjs` | plain reproductions of the TypeScript findings |
| `inputs/` | the minimised inputs |

```bash
rustup toolchain install nightly && cargo install cargo-fuzz --locked
(cd ts && npm install)
(cd rust && cargo build --release --bins)
./run-all.sh 1260                      # every target for 21 minutes, logs in logs/
(cd rust && cargo test --release --test repro -- --nocapture)
node repro/ts.mjs
(cd rust && cargo run --release --bin markup_slow) && (cd ts && node slow.mjs)
```
