# Contributing

Read [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) before you change the
protocol; it says how Schatter works and why.

## What a change is held to

- **The server trusts no client** (`server/`). Every field is checked on
  the server, everything has an end, authority is decided from the database
  at every request, and what is stored or fans out is on a budget. The
  rules are in the architecture document under "Clients are not trusted".
  A new request or rule comes with a test in `server/tests/protocol.rs`
  where a client misbehaves.
- **The core trusts no server** (`core/`, `native/`). Nothing a server, a
  network or a file sends may panic, hang or grow without end. A new frame
  or rule comes with a test in `core/tests/hostile.rs` where a server
  misbehaves, and a line in the frames of `core/tests/damaged.rs`.
- A gap that is left open is said plainly and listed under "Known gaps" in
  the architecture document.
- The client speaks English and German; a new text needs both
  (`client/src/locales/`), and `pnpm --dir client check` holds them to each
  other.

## Checks

```bash
cargo fmt --all
```

```bash
cargo clippy --workspace --all-targets
```

```bash
cargo test --workspace
```

```bash
pnpm --dir client check
```

```bash
pnpm --dir client test
```

The browser tests and what they need are in [docs/development.md](docs/development.md);
the native client has checks of its own, in [native/README.md](native/README.md).
The same checks run on every pull request.

## Licence

Schatter is under the [AGPL-3.0-or-later](LICENSE). What you contribute is
under it too.

Found a hole? See [SECURITY.md](SECURITY.md) first.
