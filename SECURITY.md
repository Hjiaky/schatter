# Security

Schatter is written for clients and servers that do not behave: the rules
are in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md), under "Clients are not
trusted" and "The Rust core". Where it does not hold to them, that is a bug
worth reporting, and one that lets someone read, write or break what they
should not is worth reporting in private.

## Reporting

Use GitHub's private report: on the repository's **Security** tab, **Report
a vulnerability**. It reaches the maintainers only. Please do not open a
public issue for it, and give us a little time before you publish.

Say what you did, what happened and what you expected, with the version or
commit, and a test or a script where you have one: the tests in
`server/tests/protocol.rs` and `core/tests/hostile.rs` show the shape.

## What is already known

The architecture document lists what is left open on purpose or for now
under "Known gaps". Something on that list needs no private report; a way
to make it worse than the list says does.

## Versions

Fixes go into `main` and the next release. There are no older lines that
get them.
