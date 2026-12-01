# fix-13: CI, release, Docker, dependencies

Branch `claude/fix-13-ci-build`. Findings from `docs/review/20-build.md`.

**Base.** `main` had moved on since the review. It gained its own `ci.yml`
(fmt, clippy, test, client check/test, e2e) and `xvfb-run -a npm run check`
in `release.yml`, among 43 other commits. To build on that and not
conflict with it, this branch first merges `origin/main` (commit `0b04e1e`).
Diff it against `origin/main`, not against the review commit.

**What "a test that fails without the fix" means here.** Every workflow
passes `actionlint` 1.7.7 with shellcheck (main's workflows did not: two
SC2035 notes). Every job's steps were run in this container where the
container allows it. The advisory scans were run before and after each
change. Details per finding, then all check results at the end.

## Findings

| ID | Status | Where / commit |
|----|--------|----------------|
| R20-1 | fixed (with main's `ci.yml`) | `fead090` |
| R20-2 | fixed before this session (`0c66423`, rustls 0.23.46) | — |
| R20-3 | fixed (xvfb from main; packaged start added) | `350aa18` |
| R20-4 | fixed | `350aa18` |
| R20-5 | fixed | `fead090`, `b9deea0` |
| R20-6 | **left open**: the targeted updates were refused in this session | — |
| R20-7 | fixed (CI tests the server under both locks) | `fead090` |
| R20-8 | fixed | `b9deea0` |
| R20-9 | fixed | `b9deea0` |
| R20-10 | fixed | `0f56ba7`, `fead090`, `0570f5d` |
| R20-11 | fixed | `fead090`, `350aa18`, `0570f5d`, `0eac909` |
| R20-12 | fixed for public repositories; skipped while the repository is private | `350aa18`, `0570f5d` |
| R20-13 | partly fixed: cross-spawn yes, minimatch no compatible fix | `f6c8dd8` |
| R20-14 | fixed | `0570f5d` |
| R20-15 | fixed as asked; packaged `--auto` checks left open (new finding) | `350aa18` |
| R20-16 | root fixed on main (curve25519-dalek 5.1.0); native still 5.0.0, with R20-6 | — |
| R20-17 | note: `spikes/` stays out of CI and out of `audit.yml` | — |
| scheduled audit | added | `0eac909` |

### R20-1: no CI on PRs or `main`: fixed

`main` already had `.github/workflows/ci.yml`, with jobs `rust` (fmt
`--check`, clippy `-D warnings --locked`, `cargo test --workspace --locked`),
`client` (check, test) and `e2e` (client build, `cargo build`, `smoke.mjs`,
`older.mjs`). It runs on `pull_request` and `push: [main]`. This branch adds:

- `workflow_call`, so `release.yml` runs the same checks (R20-4). The
  concurrency group is now `${{ github.workflow }}-${{ github.ref }}`, so a
  release's call cannot cancel, or be cancelled by, the checks of a push.
- `persist-credentials: false` on every checkout (R20-11), and pnpm pinned
  to `10.28.0`, not `latest-10` (the version that passed all checks).
- The jobs `msrv` (R20-10), `native-lock` (R20-7) and `docker` (R20-5).

All actions are pinned by SHA, and top-level permissions are `contents: read`.

Verified: each job's commands ran locally on this branch and passed. See
"Check results".

### R20-3: the release never published: fixed

`main` already ran `xvfb-run -a npm run check`. Reproduced here: with
`CI=true` and no `DISPLAY`, `npm run check` fails with the same 22 checks
listed as failing and "The platform failed to initialize", as every
release run did. Under `xvfb-run -a` all checks print `ok` and it exits 0.
`npm run dist` built `Schatter-0.1.13.AppImage` here. Once `linux` and
`windows` pass, the `release` job runs `gh release create` as before.
**Not done:** a re-run for an existing tag. Pushing tags is outside this
session; the owner should push the next `v*` tag after the merge.

### R20-4: releases built untested: fixed

`release.yml` now begins with `checks: uses: ./.github/workflows/ci.yml`.
`linux` and `windows` both have `needs: checks`. A release therefore runs
fmt, clippy, every Rust test, the MSRV build, the server under native's
lock, the client checks and tests, both e2e runs, and the Docker image
before anything is packaged.

### R20-5: Docker image never built: fixed

The `docker` job in `ci.yml` builds the image and checks that it runs as
`10001:10001`. It starts the image twice: over plain HTTP, and with
`SCHATTER_TLS_SELF_SIGNED=true`. Each container must report `healthy`.
`schatter-health` against a port nothing listens on must fail.

Verified locally: the three digests pull, and the `client` stage builds
with pinned pnpm. The two Debian stages could not be built here, because
`deb.debian.org` and every Debian mirror are refused by this container's
egress policy (403 / no DNS). The first CI run of the `docker` job is the
first full build. The health script was tested against a real server on
the host. In plain mode it exits 0 while the server runs and 7 after it
stops. With self-signed HTTPS on `SCHATTER_LISTEN=0.0.0.0:8443` it also
exits 0 while running and 7 after stopping.

Not done: publishing the image (open question 5 of the report; an owner's
decision).

### R20-6: advisories in `native/Cargo.lock`: left open

The scope allowed `cargo update -p <crate> --precise <version>` in
`native/`, one crate at a time. This session's permission classifier
refused that command twice. `CLAUDE.md` says never to run `cargo update`
in `native/`. I did not work around the refusal, for example by editing
`Cargo.lock` by hand.

`cargo audit` 0.23.0 on `native/Cargo.lock` today: **3 vulnerabilities**
(exit 1).

| Crate | Locked | Advisory | Fixed in | Root lock has |
|---|---|---|---|---|
| bytes | 1.10.1 | RUSTSEC-2026-0007 | ≥ 1.11.1 | 1.12.1 |
| url | 2.5.7 | RUSTSEC-2026-0592 | ≥ 2.5.9 | — |
| curve25519-dalek | 5.0.0 | RUSTSEC-2026-0620 | ≥ 5.1.0 | 5.1.0 |

Warnings (unsound): tokio 1.48.0 (-0386, root 1.54.1), anyhow 1.0.100
(-0190, root 1.0.104), rand 0.9.2 (-0097, root 0.9.5), rustix 1.1.2 (-0486,
root 1.1.6), event-listener 5.4.1 (-0221, root 5.4.2). Yanked: spin 0.9.8,
wasmi 2.0.2, wasmi_core 2.0.2. The rest are unmaintained, with no fix.

To be run by a session or a person allowed to. Do it one at a time, check
after each that only that crate (and what it strictly needs) moved, then
run native's fmt/clippy/test/e2e.sh:

```
cd native
cargo update -p bytes --precise 1.12.1
cargo update -p url --precise 2.5.9
cargo update -p curve25519-dalek --precise 5.1.0
cargo update -p tokio --precise 1.54.1
cargo update -p anyhow --precise 1.0.104
cargo update -p rand@0.9.2 --precise 0.9.5
cargo update -p rustix@1.1.2 --precise 1.1.6
cargo update -p event-listener --precise 5.4.2
```

The `native-lock` job in `ci.yml` keeps working after these updates. It
checks that the root's dev-dependencies did not move native's shared
crates; it does not check how old they are.

Proposed Known-gaps wording: *"`native/Cargo.lock` holds bytes 1.10.1,
url 2.5.7 and curve25519-dalek 5.0.0, each with a RustSec advisory, plus
five unsound crates. Fixed versions exist and are those in the root lock.
`audit.yml` fails on this lock until they are taken with targeted
`cargo update -p … --precise` (fix-13 lists the commands)."*

### R20-7: the server under two lockfiles: fixed in CI

Drift today: the two locks share 308 crate names, and 116 of them differ
in version. Examples, root vs native: tokio 1.54.1 vs 1.48.0, bytes 1.12.1
vs 1.10.1, tokio-rustls 0.26.6 vs 0.26.2, clap 4.6.7 vs 4.5.60, anyhow
1.0.104 vs 1.0.100, curve25519-dalek 5.1.0 vs 5.0.0. Native is newer in a
few places: hyper 1.13.0 vs 1.12.0, serde 1.0.228 vs 1.0.229 (root newer),
rand 0.10.4 vs 0.10.3.

I took the conservative option and kept native's server tests. They check
the server together with the native client, which the root suite cannot.
The new CI job `native-lock` runs on every PR:

1. It copies `native/Cargo.lock` over `Cargo.lock` and runs
   `cargo test --workspace`. That runs server, core and proto, with every
   test, under native's versions. Cargo keeps each locked version and adds
   only the root's dev-dependencies, such as tokio-tungstenite 0.30.
2. It checks that no crate present in `native/Cargo.lock` was resolved to
   another version. Against native's lock this passes; against the root
   lock it lists 100+ crates, so the check is real.

Why not inside `native/`: `cargo check -p schatter-server` there panics in
cargo (`did not find features for (schatter-server, NormalOrDev)`), because
the server is only a dev-dependency there.

Verified locally: server lib 98, `protocol.rs` 115 and `rtc.rs` 3 tests
all pass under native's versions.

### R20-8: bases drift: fixed

`node:22-trixie-slim`, `rust:1-slim-trixie` and `debian:trixie-slim` are each
pinned `@sha256:`. The digests were read from two independent Docker Hub
mirrors, `mirror.gcr.io` and `public.ecr.aws/docker/library`; they agree,
and all three pull. The builder and runtime both have Debian GLIBC
2.41-12+deb13u5. The pinned rust image is rustc 1.100.1, above the 1.89
MSRV. A comment in the Dockerfile says how to move all three together.

### R20-9: no healthcheck, floating UID: fixed

`groupadd --gid 10001` / `useradd --uid 10001`, and `USER 10001:10001`.

`HEALTHCHECK` runs `/usr/local/bin/schatter-health`, which curls `/api/info`.
It reads the server's own variables:

- `SCHATTER_LISTEN` sets the port.
- With `SCHATTER_DOMAIN`, `SCHATTER_TLS_SELF_SIGNED` (clap's falsy values
  count as off) or `SCHATTER_TLS_CERT`, it uses HTTPS on 443 with `-k`, and
  `--resolve <first domain>:<port>:127.0.0.1` so SNI matches.
- Otherwise it uses HTTP on 4747.

Curl and its certificates are installed for this alone. Two limits:

- A server configured by command-line flags instead of variables needs its
  own `--health-cmd`.
- Under ACME the container is unhealthy until the first certificate is
  obtained (start period 60 s).

A `--health` mode in the server binary would remove both limits and curl.
That is outside this scope (`server/`).

### R20-10: MSRV: fixed

- `core` and `proto` now have `rust-version.workspace = true` (1.89).
- The native workspace has `rust-version = "1.95"` in
  `[workspace.package]`, inherited by its five packages. The highest that
  any crates.io crate in `native/Cargo.lock` declares is 1.90
  (ordered-float 5.5.1). But Rune, a git dependency that declares nothing,
  uses `str::floor_char_boundary` (stable in 1.91) and `if let` guards
  (stable in 1.95). `cargo +1.90`, `+1.91` and `+1.94` fail in
  rune-text / rune-edit; `cargo +1.95 check --workspace --all-targets
  --locked` passes.
- `ci.yml` → `msrv` runs `cargo +1.89 check --workspace --all-targets --locked`.
  It passed here.
- `native.yml` gains the same check for 1.95.
- Without the field, an older toolchain fails deep in the build, in Rune.
  With it, cargo refuses at once: "schatter-audio@0.1.0 requires rustc
  1.95".

No `rust-toolchain.toml`: it would pin every developer's toolchain, and a CI
job on the MSRV gives the guarantee without that.

### R20-11: persist-credentials: fixed

All 12 `actions/checkout` steps across the four workflows set
`persist-credentials: false`.

### R20-12: provenance; native packages released: fixed where GitHub allows

- `release.yml` → `release` and `native.yml` → the new `release` job run
  `actions/attest-build-provenance` v4.2.2 (pinned by SHA). The job has
  `id-token: write` and `attestations: write` on that job only.
- **The step is skipped while the repository is private.** GitHub offers
  artifact attestations to public repositories, and to private ones only
  on Enterprise Cloud; `hjiaky/schatter` is private. Without the skip it
  would fail every release. It switches itself on if the repository goes
  public.
- `native.yml` now publishes on `native-v*` tags. It downloads both
  platforms' artifacts, drops their per-job `SHA256SUMS`, sums all files
  once, and runs `gh release create --verify-tag`.

Proposed Known-gaps wording, added to gap 18: *"Build provenance is
attested only while the repository is public: GitHub does not offer
attestations to private repositories without Enterprise Cloud."*

### R20-13: npm audit in desktop: partly fixed

`npm update cross-spawn --package-lock-only` moved only cross-spawn, from
7.0.6 to 7.1.2 (critical GHSA-ghv9-86vm-4v8m). `npm audit fix` would also
have moved electron-builder and nine other packages, so I did not use it.
`npm audit --audit-level=high` now exits 0; on the old lock it exited 1.

minimatch (moderate: GHSA-g3hv-75wg-m249, GHSA-c859-jr93-m5j4) is fixed
only in ≥ 11.0.8. app-builder-lib 26.18 needs `^10.2.5` and
@electron/universal needs `^9.0.3`, so no compatible version exists; npm
offers only a downgrade of electron-builder to 24. It is build-time only,
and its patterns are the repository's own. `audit.yml` lists it but fails
only at high. The electron version is untouched (fix-11).

### R20-14: NSIS: fixed

`makensis -VERSION` must be `v3.11`. The runner's copy is used if it is
that version. Otherwise it runs
`choco install nsis --version 3.11 --allow-downgrade`, and the step fails
if the result is still not v3.11. Not verifiable here: Chocolatey's site is
refused by this container's egress policy and there is no Windows runner.
If 3.11 is ever missing on Chocolatey, the step fails loudly instead of
drifting.

### R20-15: packaged app never started: fixed as asked; new finding

- `client/scripts/desktop.check.mjs` now runs in the Windows release job.
- After `npm run dist`, `.github/scripts/packaged-start.mjs` starts the
  AppImage, extracted with `APPIMAGE_EXTRACT_AND_RUN=1` under xvfb. On
  Windows it starts the app the NSIS installer installed with `/S`. Each
  must still be running after 20 s; the script then ends the whole process
  tree.
- Verified here: the real AppImage passes and leaves no process behind. A
  binary that exits fails the step, and so does the AppImage without a
  display.

**New finding, for fix-11 / the docs session.** The packaged AppImage
started with `--auto` never prints a `CHECK` line and does not exit
(observed for 5 min under xvfb, with `SCHATTER_CSP` set), although the
unpacked `electron . --auto` passes every check. Since `--auto` prints
results only at the end, the hanging check is unknown. A likely suspect:
`single` spawns `process.execPath` with `import.meta.dirname` as an app path.
That path is inside the asar, and the `onlyLoadAppFromAsar` fuse is on. So
the packaged CI step checks that the app starts and stays up, not the full
`--auto` list. Proposed Known-gaps wording: *"The desktop app's `--auto`
checks run only unpacked (`electron .`). Packaged, they do not finish, so CI
checks only that the AppImage and the installed Windows app start and keep
running."*

### R20-16, R20-17: notes

- R20-16: `main` already has curve25519-dalek 5.1.0 in the root lock, so
  `cargo audit` on `Cargo.lock` is clean, with one unmaintained warning
  (chrono). Native still has 5.0.0; see R20-6.
- R20-17: `spikes/` is in no workflow and not in `audit.yml`, on purpose.

### Scheduled advisory scan: added

`.github/workflows/audit.yml` runs Mondays at 05:17 UTC, on
`workflow_dispatch`, and whenever a lockfile changes. It has two jobs:

- `cargo`: a matrix over `Cargo.lock` and `native/Cargo.lock`, running
  `cargo audit --file` with cargo-audit 0.23.0 `--locked`. Vulnerabilities
  fail the job; unsound, unmaintained and yanked crates are warnings.
- `npm`: `pnpm audit` for client and e2e, and `npm audit --audit-level=high`
  for desktop.

Results here:

| Lock | Result |
|---|---|
| root `Cargo.lock` | clean (1 warning) |
| `native/Cargo.lock` | **3 vulnerabilities**, fails until R20-6 is done |
| client | no known vulnerabilities |
| e2e | no known vulnerabilities |
| desktop | passes at high (6 moderate) |

## Protocol / compatibility

No protocol change. Nothing that other implementations can see.

## Check results (this container)

| Check | Result |
|---|---|
| `actionlint` 1.7.7 + shellcheck, all workflows | **pass** (main's: 2 infos) |
| every `uses:` pinned by 40-hex SHA | yes |
| `cargo fmt --all -- --check` | pass |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | pass |
| `cargo test --workspace --locked` | pass (core 23+5+21+10+2, proto 5, server 98, protocol 115, rtc 3) |
| `cargo +1.89 check --workspace --all-targets --locked` (msrv job) | pass |
| native lock in root: `cargo test -p schatter-server` + version guard | pass; guard fails against the root lock, as it should |
| `pnpm --dir client check` / `test` | pass / pass |
| `pnpm --dir client build && cargo build`, `node e2e/smoke.mjs` | All 111 steps passed |
| `node e2e/older.mjs` | All 13 steps passed |
| `docker build` (full) | **blocked**: Debian mirrors refused by the egress policy; client stage builds, digests pull |
| health script vs. real server (plain, self-signed) | pass while running, fail when stopped |
| desktop `npm ci`, `npm run dist` | pass (Schatter-0.1.13.AppImage) |
| `CI=true xvfb-run -a npm run check` | pass; without a display it fails as the release runs did |
| packaged-start on the AppImage | pass; fails for a binary that exits |
| `cargo audit` root / native | clean / 3 vulnerabilities (R20-6) |
| `npm audit --audit-level=high` desktop | pass (fails on the old lock) |
| `pnpm audit` client / e2e | clean / clean |
| native `cargo fmt --check` / clippy `-D warnings` / `cargo test --workspace --locked` | pass / pass / pass |
| native `./e2e.sh` | **fail**: `tests/look.rs` "the program never said: a game from the button" (known on main, fix-09) |
| native `./interop.sh` | **fail**: waits for `member-<id>` (known on main, fix-09) |
| native `cargo +1.95 check --workspace --all-targets --locked` | pass (1.94 fails: Rune's `if let` guards) |

## Doc changes needed

1. **`README.md` → Docker** (after the `docker run` line). Add: *"The
   image runs as UID/GID 10001. For a directory on the host instead of a
   volume, prepare it with `sudo install -d -o 10001 -g 10001 -m 700
   /srv/schatter`. Its health check asks `/api/info` and reads the same
   variables as the server (`SCHATTER_LISTEN`, `SCHATTER_DOMAIN`,
   `SCHATTER_TLS_*`). A server configured by command-line flags needs
   `--health-cmd` of its own, or `--no-healthcheck`. The base images are
   pinned by digest; the Dockerfile says how to move them."*
2. **`README.md` → "Desktop app: releases".** Say that a `v*` tag first
   runs every check of `ci.yml`, builds the AppImage and installer, starts
   each once, and publishes them with `SHA256SUMS`. Add that a
   `native-v*` tag now publishes the native client the same way, and that
   provenance is attested (`gh attestation verify`) only while the
   repository is public.
3. **`docs/ARCHITECTURE.md` → Known gaps 18.** Unpinned base images and
   pnpm are fixed: digests in the Dockerfile, pnpm 10.28.0 in Docker and
   CI. Keep "unsigned releases" and "`SHA256SUMS` next to what it sums".
   Add the provenance sentence from R20-12.
4. **`docs/ARCHITECTURE.md` → Known gaps (new).** Add the R20-6 wording
   (native lock advisories) until the targeted updates land, and the
   R20-15 wording (packaged `--auto` checks do not finish).
5. **`docs/testing.md`.** List what CI runs:
   - `ci.yml` on every PR and push to `main`: rust, msrv, native-lock,
     client, e2e, docker
   - `audit.yml` weekly and on lock changes
   - `native.yml` by hand or on `native-v*` tags, now also fmt and MSRV
   - `release.yml` on `v*` tags, after all of `ci.yml`

   Note that `interop.sh` and `share-sound.sh` etc. stay native-only.
6. **`native/README.md`** (near the "never `cargo update`" rule). Add:
   *"Security fixes are taken one crate at a time with
   `cargo update -p <crate> --precise <version>`, preferring the version in
   the root `Cargo.lock`, and checking that nothing else moved. The
   workspace declares `rust-version` 1.95, which Rune's code needs
   (`if let` guards); `native.yml` checks it. Moving Rune to another commit
   may raise it."*
7. **`CLAUDE.md` → Checks** (optional). Note that `ci.yml` runs this list
   on every PR except the native block, and that `cargo +1.89 check` is the
   MSRV check.
8. **`docs/review/README.md`.** Mark R20-1, R20-3, R20-4, R20-5, R20-7 to
   R20-11, R20-14 and R20-15 done. R20-12 is done for public repositories.
   R20-13 is partly done. R20-6 is open.
