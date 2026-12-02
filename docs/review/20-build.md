# Review 20: build, CI, release and dependencies — gap report

Reviewed on 2026-12-01 against `main` (working tree clean). No code was changed.

## 1. Scope

- `Dockerfile`, `.dockerignore`
- `.github/workflows/native.yml`, `.github/workflows/release.yml`, and the run history of both
  (`gh api repos/hjiaky/schatter/actions/runs`)
- `Cargo.toml` / `Cargo.lock` (root workspace: `proto`, `core`, `server`), `native/Cargo.toml` /
  `native/Cargo.lock`, `spikes/gpui/Cargo.toml` / `Cargo.lock`
- `client/package.json` + `pnpm-lock.yaml`, `desktop/package.json` + `package-lock.json`,
  `e2e/package.json` + `pnpm-lock.yaml`
- Where they touch the release chain: `desktop/build.mjs`, `desktop/check.mjs`, `desktop/update.js`,
  `server/src/desktop.rs`, `README.md` ("Docker", "Desktop app: releases"),
  `docs/ARCHITECTURE.md` → Known gaps 18
- The full "Checks" list of `CLAUDE.md`, run in this container (section 5)

Already documented and therefore not counted as new, but listed for completeness where they
interact with new findings: `docs/ARCHITECTURE.md:1449-1461` (Known gap 18: unpinned base
images and pnpm, unsigned releases, `SHA256SUMS` next to what it sums, desktop update trusting
the offering server's hash).

## 2. Findings

| ID | Severity | Where | Summary |
|----|----------|-------|---------|
| R20-1 | high | `.github/workflows/*` (absent) | No CI runs on pull requests or pushes to `main`: none of the `CLAUDE.md` Checks for server, core, proto or client run automatically |
| R20-2 | high | `native/Cargo.lock` (rustls 0.23.33, rustls-webpki 0.103.7) | The native client's TLS stack carries 9 RustSec advisories, incl. acceptance of distrusted intermediates and a PQ-downgrade; the root lock is patched, the native lock is not and the "no `cargo update`" rule keeps it there |
| R20-3 | high | `.github/workflows/release.yml:30-32` | Every release run has failed: `npm run check` aborts without a display on `ubuntu-latest`; no GitHub release has ever been published (0 releases, 8 failed runs) |
| R20-4 | medium | `.github/workflows/release.yml:23-64` | A release is built from a tag without running any test (no `cargo test`, no client `check`/`test`, no e2e) |
| R20-5 | medium | `Dockerfile` (whole), workflows | The Docker image is built nowhere in CI and never published; the Dockerfile can break unnoticed |
| R20-6 | medium | `native/Cargo.lock` (tokio 1.48.0, bytes 1.10.1, url 2.5.7 …) | Further advisories in the native lock: `url` stack overflow, `bytes` overflow, `tokio`/`rand`/`anyhow`/`rustix`/`event-listener` unsoundness |
| R20-7 | medium | `native/Cargo.toml:124` | The server is compiled and tested under a second lockfile with older crates; `server/tests` in native run against versions the shipped server never uses |
| R20-8 | low | `Dockerfile:13,25` | Builder `rust:1-slim` and runtime `debian:stable-slim` float independently; glibc of builder may run ahead of runtime |
| R20-9 | low | `Dockerfile:25-33` | No `HEALTHCHECK`; non-fixed UID for `schatter` (bind mounts / image rebuilds) |
| R20-10 | low | `Cargo.toml:14`, `core/Cargo.toml:1-7`, `proto/Cargo.toml:1-7`, `native/Cargo.toml:5-9` | MSRV declared only by `server`; `core`, `proto` and the native workspace declare none; no CI job builds with 1.89; no `rust-toolchain.toml` |
| R20-11 | low | `.github/workflows/native.yml:25,88`, `release.yml:14,45` | `actions/checkout` keeps the `GITHUB_TOKEN` in `.git/config` (`persist-credentials` default) while third-party build scripts run |
| R20-12 | low | `.github/workflows/release.yml:66-84`, `native.yml:62-82` | No build provenance / attestation; native packages are only workflow artifacts (90-day retention), never released |
| R20-13 | low | `desktop/package-lock.json` (cross-spawn 7.0.6, minimatch) | `npm audit`: 1 critical, 6 moderate — all build-time only (electron-builder) |
| R20-14 | low | `.github/workflows/native.yml:109` | `choco install nsis` takes whatever version the feed serves that day |
| R20-15 | low | `.github/workflows/release.yml:25,56` | `desktop.check.mjs` runs on the Linux release job but not on Windows; the packaged AppImage/installer of the desktop app are never started in CI (only `node_modules/.bin/electron .`) |
| R20-16 | info | `Cargo.lock` (curve25519-dalek 5.0.0) | RUSTSEC-2026-0620 (AVX-512 backend); not reachable with default build flags |
| R20-17 | info | `spikes/gpui/Cargo.lock` | 37 advisories (quinn-proto, h2, quick-xml, rustls …) in a throwaway not built anywhere |
| R20-18 | info | `.github/workflows/*` | Positive: all actions pinned by commit SHA; `permissions: contents: read` at top, `contents: write` only on the `release` job; no `pull_request_target`; no `${{ }}` expansion of untrusted input inside `run:`; no secrets other than `github.token` |

### R20-1 — high — No CI on pull requests or `main`

- **Where:** `.github/workflows/native.yml:8-16` (only `workflow_dispatch` and tags `native-v*`),
  `.github/workflows/release.yml:3-5` (only tags `v*`). There is no other workflow and no other CI
  configuration in the repository (`ls -a` at the root: only `.github/`).
- **Impact:** `CLAUDE.md` makes `cargo test --workspace` with `server/tests/protocol.rs`
  ("Each new request or rule gets a test … where a client misbehaves") and `core/tests/hostile.rs`
  the guard of the trust rules. Nothing runs them unless a person does. A PR that breaks
  `protocol.rs`, or deletes a hostile test, merges green. The root workspace (`server`, `core`,
  `proto`) is never built in CI at all — `native.yml` builds `core` and `proto` only as path
  dependencies of the native client, and only on a manual dispatch or a native tag.
- **Scenario:** a contributor's PR changes a bound in `server/src/budget.rs`; the matching test
  in `server/tests/protocol.rs` fails. No check appears on the PR; it is merged; the Docker image
  built from `main` ships with the regression.
- **Fix:** add `.github/workflows/ci.yml` on `pull_request` and `push: branches: [main]` with
  `permissions: contents: read`, SHA-pinned actions, and jobs for: `cargo fmt --all -- --check`,
  `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked`,
  `pnpm --dir client install --frozen-lockfile && pnpm --dir client check && pnpm --dir client test`,
  and (needs both builds) `node e2e/smoke.mjs` and `node e2e/older.mjs`. Optionally a path-filtered
  job for `native/` on changes under `native/`, `core/`, `proto/`. Make them required checks
  (branch protection needs GitHub Pro or a public repository: `gh api …/branches/main/protection`
  answered 403 "Upgrade to GitHub Pro").

### R20-2 — high — The native client's TLS stack is behind on security fixes

- **Where:** `native/Cargo.lock`: `rustls 0.23.33`, `rustls-webpki 0.103.7`. The root
  `Cargo.lock` has `rustls 0.23.46`, `rustls-webpki 0.103.17`. `core/Cargo.toml:15,22,24` uses
  rustls + `webpki-roots` to check server certificates; the native client compiles `core` under
  `native/Cargo.lock` (`native/Cargo.toml:48`).
- **Advisories (RustSec, matched against the lock; section 3):** RUSTSEC-2026-0382 (distrusted
  emSign intermediates with publicly known keys accepted), -0349 (unauthenticated ServerHello
  downgrades later connections to classical key exchange — this client asks for
  `prefer-post-quantum`), -0285 (handshake messages accepted across encryption levels), -0348
  (1 GiB pre-auth allocation via brotli cert decompression), -0346 (`Debug` leaks secrets),
  -0049/-0098/-0099 (CRL / name constraints), -0104 (reachable panic in CRL parsing).
- **Impact:** `CLAUDE.md` → "The core trusts no server" says the server proves its key and the
  core checks certificates as a browser does (`docs/ARCHITECTURE.md:843`, gap 17). In the shipped
  native binary that check is the vulnerable one: a network attacker holding a certificate chained
  through an emSign intermediate (if the corresponding root is in `webpki-roots 1.0.12`) can
  impersonate a server to the native client; gap 17 notes that login is not bound to the TLS
  channel, so this becomes a relayed login.
- **Why it persists:** `native/README.md:128-131` forbids `cargo update` there. That rule is about
  moving *everything*; a targeted bump is not forbidden but not done either.
- **Fix:** `cd native && cargo update -p rustls --precise 0.23.46 && cargo update -p rustls-webpki --precise 0.103.17`
  (targeted, not a full update), then the native checks. Add an advisory scan for **both** locks
  to CI (R20-1), e.g. `rustsec/audit-check` pinned by SHA, or `cargo deny check advisories` in
  each workspace; and a note in `native/README.md` that security bumps are done with
  `cargo update -p <crate> --precise`.

### R20-3 — high — The release workflow has never published a release

- **Where:** `.github/workflows/release.yml:30-32`:
  `# No display needed: check.mjs adds --ozone-platform=headless under CI …` then `npm run check`.
- **Evidence:** `gh api repos/hjiaky/schatter/actions/runs` — `release` runs for `v0.1.8`,
  `v0.1.9`, `v0.1.10`, `v0.1.11`, `v0.1.12` (2026-12-01) all `failure` in job `linux`, step
  `Run npm run check`; log of run 46558334396:
  ```
  failed: origin, bridge, permission, booted, … update, close
  (process:2469): Gtk-ERROR **: … Can't create a GtkStyleContext without a display connection
  …/electron exited with signal SIGABRT
  ```
  Earlier runs (`v0.1.0`, `v0.1.3`, `native-v0.1.0`) never started: "The job was not started
  because recent account payments have failed or your spending limit needs to be increased".
  `gh api repos/hjiaky/schatter/releases` → `0`.
- **Impact:** `README.md:159-168` promises the workflow "publishes … as a GitHub release". It
  never has. The `release` job (`needs: [linux, windows]`) is skipped every time, so operators who
  put packages into `{data_dir}/desktop` (`server/src/desktop.rs:1-4`) for the in-app update must
  get them elsewhere (self-built or from workflow artifacts), outside any published `SHA256SUMS`.
  The comment on line 30 is false: `--ozone-platform=headless` does not stop GTK from asking for a
  display in Electron 44.
- **Fix:** run the check under a virtual display: `xvfb-run -a npm run check` (xvfb is on
  `ubuntu-latest`), and correct the comment; or make `check.mjs` not touch GTK. Re-run for the
  current tag once green.

### R20-4 — medium — Releases are built untested

- **Where:** `.github/workflows/release.yml:23-32` (linux) and `54-59` (windows): install, build,
  `desktop.check.mjs` (linux only), `npm ci`, `npm run dist`, `npm run check` (linux only).
- **Impact:** the desktop package embeds `client/dist`; `pnpm --dir client check` / `test` and the
  e2e smoke are not run before the build is published. Together with R20-1 nothing in CI ever runs
  them.
- **Fix:** make `release.yml` `needs:` the CI workflow's jobs (or call it with
  `workflow_call`), or at least add `pnpm --dir client check && pnpm --dir client test` before
  `pnpm --dir client build`.

### R20-5 — medium — The Docker image is never built in CI

- **Where:** `Dockerfile`; neither workflow mentions it. `README.md:147-152` tells operators to
  `docker build` it themselves.
- **Impact:** the Dockerfile is the documented way to run the server, yet any break (a new
  system dependency of `aws-lc-sys`, a Rust version above `rust:1-slim`, a missing `COPY` for a
  new workspace member — `Dockerfile:18-21` copies `proto`, `core`, `server` by hand) surfaces
  only at an operator's build. No image is published, so every operator builds with the floating
  bases of gap 18 on their own day.
- **Fix:** a CI job `docker build .` on PRs touching `Dockerfile`, `Cargo.*`, `server/`, `core/`,
  `proto/`, `client/`; optionally publish to GHCR on `v*` with digest-pinned bases and
  `actions/attest-build-provenance`.

### R20-6 — medium — Other advisories in `native/Cargo.lock`

- **Where / what:** `url 2.5.7` RUSTSEC-2026-0592 (stack overflow in `Url::origin()` on nested
  `blob:` URLs); `bytes 1.10.1` RUSTSEC-2026-0007 (integer overflow in `BytesMut::reserve`);
  unsound: `tokio 1.48.0` (-0386), `rand 0.9.2` (-0097), `anyhow 1.0.100` (-0190),
  `rustix 1.1.2` (-0486), `event-listener 5.4.1` (-0221). Root lock has the fixed `tokio 1.54.1`,
  `bytes 1.12.1`, `anyhow 1.0.104`, `rand 0.9.5`.
- **Impact:** the native client parses addresses and bytes that come from servers
  (`CLAUDE.md`: "nothing a server … sends may panic, hang or grow without end"). Whether the
  vulnerable `url` / `bytes` paths are reachable from server input was not traced in this review
  (`grep Url::origin native/src core/src` finds no direct call; it may be reached through a
  dependency). Marked unverified reachability.
- **Fix:** as R20-2, targeted `cargo update -p <crate> --precise <fixed>` for each.

### R20-7 — medium — Server code built under two different lockfiles

- **Where:** `native/Cargo.toml:124` `schatter-server = { path = "../server" }` (dev-dependency),
  plus `core` and `proto` as normal dependencies (`native/Cargo.toml:48-49`).
- **Impact:** the native interop tests exercise the server with `tokio 1.48`, `rustls 0.23.33`
  etc., while the shipped server is built with the root lock. A server regression that only
  shows with one set of versions is tested against the other. It also forces the server to keep
  compiling with the native lock's older crates (README notes `libc ≥ 0.2.180` already).
- **Fix:** document it as a deliberate split, and keep native's copies of shared crates at least
  as new as the root's (a CI step comparing the versions of crates present in both locks).

### R20-8 — low — Builder and runtime bases drift independently

- **Where:** `Dockerfile:13` `FROM rust:1-slim`, `Dockerfile:25` `FROM debian:stable-slim`.
- **Impact:** `rust:1-slim` follows the Rust image maintainers' choice of Debian release, `debian:stable-slim`
  follows Debian's. On a Debian release change the two can differ for a while; a binary linked
  against a newer glibc fails at start with `GLIBC_2.xx not found`. (Unpinned digests are gap 18.)
- **Fix:** name the same codename in both (`rust:1-slim-trixie` / `debian:trixie-slim`), and pin
  digests as gap 18 suggests.

### R20-9 — low — No healthcheck; UID not fixed

- **Where:** `Dockerfile:25-33`; `Dockerfile:27` `useradd --system` picks the next free system UID.
- **Impact:** orchestrators see "running" even when the server is wedged; with a bind mount
  (`-v /srv/schatter:/data`) the operator must guess the UID, and `chmod 700` on `/data`
  (`Dockerfile:27`) only applies to the image's directory, not to a bind mount. A different base
  image can shift the UID and lock the existing volume out.
- **Fix:** `useradd --system --uid 10001 …`, document it next to `README.md:151`; add
  `HEALTHCHECK` against an endpoint that exists (e.g. `/api/info`) — the runtime image has no
  `curl`, so the binary would need a `--health` mode or a tiny static probe.

### R20-10 — low — MSRV declared for one crate of three

- **Where:** `Cargo.toml:12-14` sets `rust-version = "1.89"` in `[workspace.package]`; only
  `server/Cargo.toml:6` inherits it. `core/Cargo.toml:1-7` and `proto/Cargo.toml:1-7` do not;
  `native/Cargo.toml:5-9` has no `rust-version`; there is no `rust-toolchain.toml` anywhere.
  CI (`native.yml:40-60`) uses whatever stable the runner image has; this container has 1.97.
- **Impact:** a change in `core` that needs a newer Rust is not flagged by Cargo for anyone on
  1.89; nothing verifies 1.89 actually builds.
- **Fix:** `rust-version.workspace = true` in `core` and `proto`; a `rust-version` in the native
  workspace; one CI job on the MSRV toolchain (or drop the claim).

### R20-11 — low — Checkout persists the token

- **Where:** `native.yml:25,88`, `release.yml:14,45` — `actions/checkout` without
  `persist-credentials: false`.
- **Impact:** the read-only `GITHUB_TOKEN` stays in `.git/config` while `build.rs` scripts of
  hundreds of crates, electron-builder and its downloads run. The token is `contents: read`, so
  the damage is bounded (reading this private repository), but there is no reason to keep it.
- **Fix:** `with: { persist-credentials: false }` on every checkout.

### R20-12 — low — No provenance; native packages never released

- **Where:** `release.yml:66-84` creates the release with `SHA256SUMS` only; `native.yml:62-82`
  uploads AppImage + `SHA256SUMS` as workflow artifacts and stops.
- **Impact:** beyond gap 18 (unsigned): there is no SLSA provenance tying a package to the commit
  and workflow that built it, which GitHub offers without a certificate. Native tag builds expire
  after the artifact retention period and are not attached to any release, although
  `server/src/desktop.rs:2-3` expects operators to drop `schatter-native-…` files from "its release
  workflow".
- **Fix:** `actions/attest-build-provenance` (SHA-pinned; `permissions: id-token: write,
  attestations: write` on that job only) for each package; a release step in `native.yml` for
  `native-v*` tags like `release.yml`'s.

### R20-13 — low — `npm audit` findings in the desktop build chain

- **Where:** `desktop/package-lock.json:1171-1172` `cross-spawn 7.0.6` (GHSA-ghv9-86vm-4v8m,
  critical: command injection on Windows when spawning batch files); `minimatch` 7.0.0–11.0.0
  (GHSA-g3hv-75wg-m249, moderate, ReDoS-type); the remaining 5 moderates are electron-builder
  packages that depend on these.
- **Reachability:** build time only (electron-builder). Arguments come from the repository, not
  from users or servers; `desktop/build.mjs:15` spawns `npx electron-builder` with fixed args.
  Not shipped in the packaged app (`desktop/package.json` → `build.files` lists only the app's own
  files). Not reachable by an attacker without write access to the repository.
- **Fix:** `npm audit fix` (non-breaking for `cross-spawn`), or an `overrides` entry
  `"cross-spawn": "^7.1.0"`; follow electron-builder for `minimatch`.

### R20-14 — low — Unpinned NSIS on Windows

- **Where:** `native.yml:108-109`.
- **Impact:** if `makensis` is absent from the runner, the installer compiler is whatever
  Chocolatey serves; the installer it makes is shipped. Chocolatey checks its package checksum,
  so this is drift rather than tampering.
- **Fix:** `choco install nsis --version <x.y> -y` (or verify the runner's preinstalled version).

### R20-15 — low — Packaged desktop app never started in CI

- **Where:** `release.yml:25` (`desktop.check.mjs` linux only), `desktop/check.mjs` starts
  `node_modules/.bin/electron .` with `--no-sandbox` under CI.
- **Impact:** what is checked is the unpacked app with the sandbox off, not the AppImage or the
  NSIS installer that users get. A packaging mistake (missing file in `build.files`) passes.
  (Moot today: see R20-3.)
- **Fix:** after `npm run dist`, start `dist/Schatter-*.AppImage --appimage-extract-and-run --auto`
  under xvfb, and on Windows install silently and start as `native.yml:116-133` does for the
  native client.

### R20-16 — info — curve25519-dalek 5.0.0 (both locks)

RUSTSEC-2026-0620: wrong results from the AVX-512 backend. For 5.0.0 the backend is used only
when built with `--cfg curve25519_dalek_backend="avx512"` or with `avx512ifma,avx512vl` target
features. There is no `.cargo/config*` and no `target-cpu` in the repository, the Dockerfile or the
workflows, so release builds are not affected. Worst case per the advisory for `ed25519-dalek`:
a valid signature under an attacker-chosen key rejected. Bump to ≥ 5.1.0 when `ed25519-dalek`
allows.

### R20-17 — info — `spikes/gpui`

`spikes/gpui/Cargo.lock` matches 37 advisories (section 3), among them quinn-proto (×8), h2,
quick-xml, rustls/rustls-webpki. `spikes/gpui/README.md` calls it a throwaway "not part of the
workspace and nothing depends on it"; it is excluded (`Cargo.toml:7`) and built by no workflow.
Recommend deleting it or noting in its README that its lock is not maintained.

### R20-18 — info — What is right

All six `uses:` are pinned by full commit SHA with a version comment (`native.yml:25,72,77,88,134`,
`release.yml:14,15,33,45,46,60,72`); top-level `permissions: contents: read` with `contents: write`
only for the job that creates the release (`release.yml:69-70`); no `pull_request_target`, no
`workflow_run`; `GITHUB_REF_NAME` reaches shell only as a quoted environment variable
(`release.yml:22,53,80`, `native.yml:30`), not through `${{ }}`; the AppImage tool is downloaded at
a fixed version and checked by SHA-256 (`native.yml:65-67`); `--locked` / `--frozen-lockfile` /
`npm ci` everywhere; the runtime image runs as a non-root user with `/data` at mode 700
(`Dockerfile:26-29`); `.dockerignore` keeps `target`, `data`, `node_modules`, `.git` out of the
context; no secrets are used, so forks get none.

## 3. Advisory scan results

`cargo install cargo-audit --locked` was refused in this environment (permission denied by the
session's auto-mode classifier), so `cargo audit` / `cargo deny` were **not** run. Instead the
public RustSec advisory database (`github.com/rustsec/advisory-db`, shallow clone of 2026-12-01)
was matched against each `Cargo.lock` with a small script (registry crates only; git dependencies
— Rune and its patched crates — are not covered; withdrawn advisories skipped; `patched` and
`unaffected` ranges honoured). Treat it as a stand-in for `cargo audit`, not a replacement.

### Root `Cargo.lock` (server, core, proto)

| Package | Version | Advisory | Kind | Reachable? |
|---|---|---|---|---|
| curve25519-dalek | 5.0.0 | RUSTSEC-2026-0620 | vuln (crypto) | No with default flags (R20-16) |
| chrono | 0.4.45 | RUSTSEC-2026-0543 | unmaintained | n/a |

### `native/Cargo.lock`

| Package | Version | Advisory | Kind | Reachable? |
|---|---|---|---|---|
| rustls | 0.23.33 | RUSTSEC-2026-0285 | vuln (CVSS C:L) | Yes — client TLS to every server (R20-2) |
| rustls | 0.23.33 | RUSTSEC-2026-0346 | vuln (local, Debug leak) | Only if session values are logged with `{:?}`; not traced |
| rustls | 0.23.33 | RUSTSEC-2026-0348 | vuln (A:L, 1 GiB pre-auth alloc) | Only if cert-compression feature enabled; not traced |
| rustls | 0.23.33 | RUSTSEC-2026-0349 | vuln (PQ downgrade) | Yes — `prefer-post-quantum` is on (`core/Cargo.toml:15`) |
| rustls-webpki | 0.103.7 | RUSTSEC-2026-0382 | vuln (distrusted intermediates) | Yes, if `webpki-roots 1.0.12` anchors the chain |
| rustls-webpki | 0.103.7 | RUSTSEC-2026-0049, -0098, -0099 | vuln (CRL / name constraints) | Partly; no CRLs configured, name constraints yes |
| rustls-webpki | 0.103.7 | RUSTSEC-2026-0104 | vuln (panic in CRL parsing) | Unlikely; no CRLs configured |
| url | 2.5.7 | RUSTSEC-2026-0592 | vuln (stack overflow) | Unverified (R20-6) |
| bytes | 1.10.1 | RUSTSEC-2026-0007 | vuln (int overflow) | Unverified (R20-6) |
| curve25519-dalek | 5.0.0 | RUSTSEC-2026-0620 | vuln (crypto) | No with default flags |
| tokio | 1.48.0 | RUSTSEC-2026-0386 | unsound | Unverified |
| rand | 0.9.2 | RUSTSEC-2026-0097 | unsound | Only with a custom logger calling `rand::rng()` |
| anyhow | 1.0.100 | RUSTSEC-2026-0190 | unsound | Only via `downcast_mut` |
| rustix | 1.1.2 | RUSTSEC-2026-0486 | unsound | Only xattr with empty buffer |
| event-listener | 5.4.1 | RUSTSEC-2026-0221 | unsound | Unverified |
| chrono, pin-utils, ttf-parser, zbus_names, zvariant, zvariant_derive | — | -0543, -0441, -0192, -0371, -0370, -0372 | unmaintained | n/a |

### `spikes/gpui/Cargo.lock` (not built anywhere)

37 matches; vulnerabilities in quinn-proto 0.11.13 (RUSTSEC-2026-0037, -0185, -0338, -0339,
-0340, -0342, -0523, -0524), quinn-udp 0.5.14 (-0538), h2 0.4.12 (-0258), quick-xml 0.30.0 /
0.37.5 (-0194, -0195), crossbeam-epoch 0.9.18 (-0204), bytes, rustls, rustls-webpki and url as in
native; plus unsound/unmaintained crates. Reachable: no (not shipped).

### npm / pnpm

| Tool | Project | Package | Advisory | Severity | Reachable? |
|---|---|---|---|---|---|
| `pnpm audit` | client | — | none | — | — |
| `pnpm audit` | e2e | — | none | — | — |
| `npm audit` | desktop | cross-spawn 7.0.6 | GHSA-ghv9-86vm-4v8m | critical | No: build time, fixed args (R20-13) |
| `npm audit` | desktop | minimatch (7.0.0–11.0.0) | GHSA-g3hv-75wg-m249 | moderate | No: build time |
| `npm audit` | desktop | @electron/universal, app-builder-lib, dmg-builder, electron-builder, electron-builder-squirrel-windows | via the two above | moderate | No: build time |

`electron 44.11.3` (`desktop/package-lock.json:1447-1448`): no advisory reported.

### Duplicates (root workspace, `cargo tree -d`)

Two majors side by side, none with an advisory: `base64` 0.22/0.23, `digest`/`block-buffer`/
`crypto-common`/`sha1` (RustCrypto 0.10 and 0.11 generations), `getrandom` 0.2/0.3/0.4, `rand`
0.9/0.10, `nom` 7/8, `pem` 3/4, `rcgen` 0.13/0.14, `syn` 2/3, `tungstenite`/`tokio-tungstenite`
0.29/0.30 (0.30 is a dev-dependency of the server, `server/Cargo.toml` dev-deps), `yasna` 0.5/0.6.
Build time and binary size only.

## 4. CI coverage vs `CLAUDE.md` Checks

| Check in `CLAUDE.md` | Run in CI? | Where |
|---|---|---|
| `cargo fmt --all` (root) | **No** | — |
| `cargo clippy --workspace --all-targets` (root) | **No** | — |
| `cargo test --workspace` (root: server, core, proto incl. `protocol.rs`, `hostile.rs`, `damaged.rs`, `rtc.rs`) | **No** | — |
| `pnpm --dir client check` | **No** | — |
| `pnpm --dir client test` | **Partly**: only `desktop.check.mjs`, on tag `v*`, Linux | `release.yml:25` |
| `pnpm --dir client build` | On tag `v*` only | `release.yml:24,55` |
| `node e2e/smoke.mjs` | **No** | — |
| `node e2e/older.mjs` | **No** | — |
| native `cargo fmt --all` | **No** | — |
| native `cargo clippy --workspace --all-targets` | Yes (`-D warnings`), manual dispatch / tag `native-v*` only | `native.yml:40` |
| native `cargo test --workspace` | Yes, manual / tag only | `native.yml:42,89` |
| native `./e2e.sh` | Yes, manual / tag only | `native.yml:46` |
| native `./interop.sh` | **No** | — |
| Docker build | **No** | — |
| advisory scan (cargo / npm) | **No** | — |

Nothing in the table runs on a pull request or on a push to `main`.

## 5. Check run results (this container, 2026-12-01)

Toolchain: rustc/cargo 1.97.0, node 22.23.5, pnpm 10.28.0, Playwright 1.63.0 (preinstalled, same as
`e2e/package.json`), 4 cores.

| Check | Result |
|---|---|
| `cargo fmt --all -- --check` | **passed** (exit 0, no diff) |
| `cargo clippy --workspace --all-targets` | **passed** (exit 0, 0 warnings) |
| `cargo test --workspace` | **passed** (exit 0) — core lib 23, `damaged.rs` 5, `hostile.rs` 16, `session.rs` 10, `voice.rs` 2; proto 4; server lib 93, `protocol.rs` 109, `rtc.rs` 2; 0 failed, 0 ignored |
| `pnpm --dir client check` | **passed** — svelte-check 248 files 0 errors 0 warnings; "style check: 49 files, no problems"; "theme check: 9 themes …"; "i18n ok: 977 texts in 2 languages" |
| `pnpm --dir client test` | **passed** (exit 0; all 15 scripts ok) |
| `pnpm --dir client build` | **passed** (vite, chunk-size warning only) |
| `cargo build` | **passed** (exit 0) |
| `node e2e/smoke.mjs` | **passed** — "All 111 steps passed." (`docs/testing.md` still says 86 steps: doc drift) |
| `node e2e/older.mjs` | **passed** — "All 13 steps passed." |
| native `cargo fmt --all -- --check` | **passed** (exit 0) |
| native clippy / test / `e2e.sh` / `interop.sh` | **blocked** — system libraries missing in this container (`pkg-config`: no xkbcommon, xkbcommon-x11, wayland-client, vulkan, alsa, libpipewire-0.3); not required by `CLAUDE.md` since nothing under `native/`, `core/`, `proto/` changed |
| `docker build .` | **blocked** — Docker CLI present but no daemon (`/var/run/docker.sock` missing) |
| `cargo audit` | **blocked** — installing `cargo-audit` was refused; substituted by the advisory-db match in section 3 |

## 6. Open questions

1. Is the absence of CI on PRs deliberate (Actions minutes / the billing stop seen on
   2026-11-17 and 2026-11-24 runs), with checks run by hand before each merge? If so, it belongs in
   Known gaps and in `CLAUDE.md`.
2. Were packages for `v0.1.8`–`v0.1.12` distributed to any server's `{data_dir}/desktop` despite
   the failed release runs? If so, from which build, and checked against what?
3. Does `webpki-roots 1.0.12` (native lock) still contain the emSign roots that make
   RUSTSEC-2026-0382 exploitable for the native client? Not checked here (the crate's source was
   not fetched).
4. Is a targeted `cargo update -p … --precise` in `native/` acceptable under the README's rule,
   or must the Rune commit move first?
5. Should the Docker image be published (GHCR) so operators stop building on floating bases, or
   stay build-it-yourself?
