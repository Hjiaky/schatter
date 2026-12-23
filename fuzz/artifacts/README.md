# Crash, timeout and OOM inputs

None. In the runs of review 21 (`docs/review/21-fuzz-server.md`), no target
produced a crash, a timeout or an out-of-memory input in server code.

Two inputs that were saved during the runs turned out to be harness faults,
not server faults, and were fixed in the harness and dropped:

- a panic in the http target's own `String::truncate`;
- one session "slow unit": 11 s of the harness waiting, 1 s at a time, for
  replies the server rightly does not send.

In December 2026 the http target stopped at its setup, for any input: the
upload of its file was a 500 because the request carried no peer address,
which `web::counted` has needed since (a connection brings one). Fixed in the
harness (the request has one now); no input is kept, since none is the cause.

New findings go to `artifacts/<target>/` (see `run.sh`). Minimise one with
`cargo +nightly fuzz tmin --sanitizer none <target> <file>` before
committing it.
