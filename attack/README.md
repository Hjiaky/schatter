# Hostile clients against a running server (review 24)

A measuring tool, not a test: it starts a release server, sends it what a
hostile client would (budgets drained over many connections, requests that
change nothing, malformed frames, bad TLS handshakes, floods, slow readers,
churn, voice churn) and records what the server did and what an honest
member saw meanwhile. Its own workspace; it builds on stable. The report is
`docs/review/24-live-attack.md`.

```sh
attack/run.sh [out-dir] [budgets|noop|malformed|tls|pressure|voice ...]
# default out-dir attack/out; no scenario = all of them (about 75 minutes)
python3 attack/summarize.py <out-dir>
```

`run.sh` builds `schatter-server` and the harness into the repository's
`target/`, raises `ulimit -n`, and runs each scenario against a fresh
server. One JSON object per measurement goes to `<out>/results.jsonl`, the
server's log to `<out>/server-*.log`. `results/2026-12-01.jsonl` is the run
of the review.
