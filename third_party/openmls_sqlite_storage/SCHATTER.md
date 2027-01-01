# An empty stand-in for `openmls_sqlite_storage`

OpenMLS 0.10.0 has an optional storage on SQLite, which nobody here uses or compiles. Its feature
for the post-quantum suites names that crate all the same (`openmls_sqlite_storage?/…`), and for
that alone Cargo resolves it, with the `rusqlite` 0.41 it asks for. The server has `rusqlite` 0.43,
and only one version of a crate that links SQLite may be in a lock file. So nothing would resolve.

This crate takes its place in the lock files (`[patch.crates-io]` in the workspaces that hold the
server). It has the name, the version and the features, and no code. If it were ever compiled and
used, the build would fail. It can go once OpenMLS and the server ask for the same `rusqlite`.
