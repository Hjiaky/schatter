//! What is measured: when each frame was handed to the core by the bot,
//! and when it came out of the listener's core, on the same clock (one
//! process). From that: loss, order, latency through the server, jitter,
//! drift; and what the native client's jitter queue would have made of it.

use std::collections::HashMap;
use std::time::Instant;

use serde_json::{Value, json};

/// One frame as the bot sent it.
#[derive(Clone, Copy)]
pub struct Sent {
    pub at: Instant,
    /// When it should have gone, by the bot's schedule.
    pub due: Instant,
    /// Its place in the stream, in 48 kHz samples (what the RTP timestamp says).
    pub time: u64,
    pub hash: u64,
}

/// One frame as the listener got it.
#[derive(Clone, Copy)]
pub struct Got {
    pub at: Instant,
    pub time: u64,
    pub hash: u64,
    pub contiguous: bool,
}

pub fn hash(data: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    data.hash(&mut h);
    h.finish()
}

fn ms(d: f64) -> f64 {
    (d * 1000.0).round() / 1000.0
}

pub fn percentiles(mut v: Vec<f64>) -> Value {
    if v.is_empty() {
        return Value::Null;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    let p = |q: f64| v[((v.len() - 1) as f64 * q).round() as usize];
    json!({ "min": ms(p(0.0)), "p50": ms(p(0.5)), "p95": ms(p(0.95)), "p99": ms(p(0.99)), "max": ms(p(1.0)) })
}

/// Least squares slope of y over x.
fn slope(points: &[(f64, f64)]) -> f64 {
    let n = points.len() as f64;
    if n < 2.0 {
        return 0.0;
    }
    let (sx, sy) = points
        .iter()
        .fold((0.0, 0.0), |a, p| (a.0 + p.0, a.1 + p.1));
    let (mx, my) = (sx / n, sy / n);
    let (mut num, mut den) = (0.0, 0.0);
    for (x, y) in points {
        num += (x - mx) * (y - my);
        den += (x - mx) * (x - mx);
    }
    if den == 0.0 { 0.0 } else { num / den }
}

/// Matches what was got to what was sent and says how it went.
/// `samples`: samples per frame (960 for 20 ms), to count what is missing.
pub fn report(sent: &[Sent], got: &[Got], samples: u64) -> Value {
    if sent.is_empty() || got.is_empty() {
        return json!({ "sent": sent.len(), "received": got.len() });
    }
    // The server moves timestamps by a constant: find it from the first
    // frame got whose bytes are among those sent.
    let by_hash: HashMap<u64, usize> = sent.iter().enumerate().map(|(i, s)| (s.hash, i)).collect();
    let Some(offset) = got.iter().find_map(|g| {
        by_hash
            .get(&g.hash)
            .map(|&i| g.time.wrapping_sub(sent[i].time))
    }) else {
        return json!({ "error": "nothing got matches anything sent" });
    };
    let by_time: HashMap<u64, usize> = sent.iter().enumerate().map(|(i, s)| (s.time, i)).collect();
    let start = sent[0].at;
    let mut latency = Vec::new();
    let mut points = Vec::new();
    let mut seen = vec![false; sent.len()];
    let (mut dup, mut wrong_bytes, mut unknown, mut reordered, mut not_contiguous) =
        (0, 0, 0, 0, 0);
    let mut newest: Option<u64> = None;
    let first_got = got[0].at;
    for g in got {
        if !g.contiguous {
            not_contiguous += 1;
        }
        let t = g.time.wrapping_sub(offset);
        if newest.is_some_and(|n| t < n) {
            reordered += 1;
        }
        newest = Some(newest.map_or(t, |n| n.max(t)));
        let Some(&i) = by_time.get(&t) else {
            unknown += 1;
            continue;
        };
        if seen[i] {
            dup += 1;
            continue;
        }
        seen[i] = true;
        if sent[i].hash != g.hash {
            wrong_bytes += 1;
        }
        let l = g.at.saturating_duration_since(sent[i].at).as_secs_f64() * 1000.0;
        latency.push(l);
        points.push((sent[i].at.duration_since(start).as_secs_f64() / 60.0, l));
    }
    // What was sent after the listener got its first frame and was not got.
    let expected: Vec<usize> = (0..sent.len())
        .filter(|&i| sent[i].at >= first_got)
        .collect();
    let lost = expected.iter().filter(|&&i| !seen[i]).count();
    let pacing: Vec<f64> = sent
        .iter()
        .map(|s| s.at.saturating_duration_since(s.due).as_secs_f64() * 1000.0)
        .collect();
    // Arrival spacing against what the timestamps say (RFC 3550 jitter).
    let mut jitter = 0.0;
    for w in got.windows(2) {
        let d_arrival = w[1].at.saturating_duration_since(w[0].at).as_secs_f64();
        let d_time = (w[1].time as f64 - w[0].time as f64) / 48_000.0;
        jitter += ((d_arrival - d_time).abs() - jitter) / 16.0;
    }
    let seconds = sent
        .last()
        .map(|s| s.at.duration_since(start).as_secs_f64())
        .unwrap_or(0.0);
    let _ = samples;
    json!({
        "seconds": ms(seconds),
        "sent": sent.len(),
        "received": got.len(),
        "lost": lost,
        "lost_of": expected.len(),
        "duplicates": dup,
        "reordered": reordered,
        "bytes_differ": wrong_bytes,
        "not_matched": unknown,
        "marked_not_contiguous": not_contiguous,
        "latency_ms": percentiles(latency),
        "drift_ms_per_minute": ms(slope(&points)),
        "rfc3550_jitter_ms": ms(jitter * 1000.0),
        "bot_late_against_schedule_ms": percentiles(pacing),
    })
}

/// The native client's handling of one voice, replayed on the arrival
/// times measured: the decode budget of `native/src/net.rs` (`AudioBudget`:
/// 1.5 × real time, 500 ms ahead at most) and the queue of
/// `native/crates/audio/src/mixer.rs` (plays from 60 ms, or after 120 ms
/// of waiting with something in it; past 200 ms cut to 100 ms), drained by
/// a sound card asking for 10 ms at a time. A model, not the client.
pub fn native_model(got: &[Got], frame_ms: f64) -> Value {
    if got.is_empty() {
        return Value::Null;
    }
    let start = got[0].at;
    let t = |i: Instant| i.duration_since(start).as_secs_f64() * 1000.0;
    let end = t(got[got.len() - 1].at) + 500.0;
    let (mut left, mut budget_at) = (500.0f64, 0.0f64);
    let (mut queue, mut playing, mut waited) = (0.0f64, false, 0.0f64);
    let (mut dropped_budget, mut cut, mut underruns, mut starved_ms) = (0.0, 0.0, 0usize, 0.0);
    let mut next = 0usize;
    let mut card = 0.0f64;
    let mut longest_queue: f64 = 0.0;
    let mut started = false;
    while card < end {
        while next < got.len() && t(got[next].at) <= card {
            let now = t(got[next].at);
            left = (left + (now - budget_at) * 1.5).min(500.0);
            budget_at = now;
            if frame_ms <= left {
                left -= frame_ms;
                queue += frame_ms;
                if queue > 200.0 {
                    cut += queue - 100.0;
                    queue = 100.0;
                }
            } else {
                dropped_budget += frame_ms;
            }
            longest_queue = longest_queue.max(queue);
            next += 1;
        }
        // The card takes 10 ms.
        if !playing {
            if queue >= 60.0 || (queue > 0.0 && waited >= 120.0) {
                playing = true;
                started = true;
                waited = 0.0;
            } else if queue > 0.0 {
                waited += 10.0;
            }
        }
        if playing {
            let take = queue.min(10.0);
            queue -= take;
            if take < 10.0 {
                playing = false;
                if next < got.len() {
                    underruns += 1;
                    starved_ms += 10.0 - take;
                }
            }
        } else if started && next < got.len() {
            starved_ms += 10.0;
        }
        card += 10.0;
    }
    json!({
        "underruns": underruns,
        "silent_ms_while_stream_ran": starved_ms,
        "dropped_by_decode_budget_ms": dropped_budget,
        "cut_from_full_queue_ms": cut,
        "longest_queue_ms": longest_queue,
    })
}

/// Thread CPU time of the calling thread, in seconds.
pub fn thread_cpu() -> f64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: a plain call with a pointer to a value on this stack.
    #[allow(unsafe_code)]
    unsafe {
        libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts);
    }
    ts.tv_sec as f64 + ts.tv_nsec as f64 / 1e9
}

/// CPU seconds (user + system) of a process, from /proc.
pub fn process_cpu(pid: u32) -> Option<f64> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let rest = stat.rsplit_once(')')?.1;
    let fields: Vec<&str> = rest.split_whitespace().collect();
    let utime: f64 = fields.get(11)?.parse().ok()?;
    let stime: f64 = fields.get(12)?.parse().ok()?;
    // SAFETY: sysconf has no preconditions.
    #[allow(unsafe_code)]
    let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) } as f64;
    Some((utime + stime) / hz)
}
