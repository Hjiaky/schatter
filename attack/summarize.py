#!/usr/bin/env python3
"""Turns <out>/results.jsonl of attack/run.sh into the measurement table of
docs/review/24-live-attack.md. Usage: python3 attack/summarize.py <out>"""
import json, sys
rows = [json.loads(l) for l in open(sys.argv[1] + "/results.jsonl")]
after = {(r["kind"], r["members"]): r["rss_15s_after_mb"] for r in rows if "rss_15s_after_mb" in r}
print("| attack | members | server RSS start → peak → 15 s after (MB) | CPU mean / peak (% of a core) | fds peak | honest p50 / p99 (ms), quiet → attack | honest login p50 / p99 (ms) | attacker: sent / rate-limited / dropped | alive, log bytes |")
print("|---|---|---|---|---|---|---|---|---|")
for r in rows:
    if r.get("scenario") != "pressure" or "attack" not in r:
        continue
    s, b, a, at = r["server"], r["baseline"], r["attack"], r["attacker"]
    f = lambda x: "—" if x is None else f"{x:.1f}"
    print(f"| {r['kind']} | {r['members']} | {s['rss_start_mb']:.0f} → {s['rss_peak_mb']:.0f} → {f(after.get((r['kind'], r['members'])))} "
          f"| {s['cpu_mean_pct']:.0f} / {s['cpu_peak_pct']:.0f} | {s['fds_peak']} "
          f"| {f(b['p50_ms'])} / {f(b['p99_ms'])} → {f(a['p50_ms'])} / {f(a['p99_ms'])} "
          f"| {f(a['login_p50_ms'])} / {f(a['login_p99_ms'])} "
          f"| {at['sent']} / {at['rate_limited']} / {at['dropped_by_server']} | {r['server_alive']}, {r['log_bytes_added']} |")
