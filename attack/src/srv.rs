//! Starts the server under test as a child process with a fresh data
//! directory, and watches it through /proc: resident memory, CPU time,
//! threads, open files, and how much it has logged.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use tokio::io::{AsyncBufReadExt, BufReader};

pub struct Srv {
    pub addr: SocketAddr,
    pub voice_port: u16,
    pub claim: String,
    pub pid: u32,
    pub log: PathBuf,
    pub dir: PathBuf,
    child: tokio::process::Child,
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn free_udp_port() -> u16 {
    std::net::UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

impl Srv {
    /// `extra` are further flags; the defaults are the server's own, apart
    /// from where it listens and keeps its data.
    pub async fn start(out: &std::path::Path, label: &str, extra: &[String]) -> Result<Srv> {
        let bin = std::env::var("SCHATTER_BIN").unwrap_or_else(|_| {
            concat!(env!("CARGO_MANIFEST_DIR"), "/../target/release/schatter").into()
        });
        let port = free_port();
        let voice_port = free_udp_port();
        let dir = out.join(format!("data-{label}"));
        let _ = std::fs::remove_dir_all(&dir);
        let log = out.join(format!("server-{label}.log"));
        let mut cmd = tokio::process::Command::new(&bin);
        cmd.arg(format!("--listen=127.0.0.1:{port}"))
            .arg(format!("--voice-port={voice_port}"))
            .arg("--voice-ip=127.0.0.1")
            .arg(format!("--data-dir={}", dir.display()))
            // A new server starts in guest mode, in which members who just
            // joined would see next to nothing.
            .args(
                (!extra.iter().any(|a| a.starts_with("--guest-mode")))
                    .then_some("--guest-mode=off"),
            )
            .args(extra)
            // The log as an operator would have it: the server's default
            // filter, no colours.
            .env_remove("RUST_LOG")
            .env("NO_COLOR", "1")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut child = cmd.spawn().with_context(|| format!("starting {bin}"))?;
        let pid = child.id().context("no pid")?;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
        for pipe in [
            Box::new(child.stdout.take().unwrap()) as Box<dyn tokio::io::AsyncRead + Unpin + Send>,
            Box::new(child.stderr.take().unwrap()),
        ] {
            let tx = tx.clone();
            let log = log.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(pipe).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    use std::io::Write;
                    if let Ok(mut f) = std::fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(&log)
                    {
                        let _ = writeln!(f, "{line}");
                    }
                    let _ = tx.send(line);
                }
            });
        }
        let mut claim = None;
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let line = tokio::time::timeout_at(deadline.into(), rx.recv())
                .await
                .context("server did not start")?
                .context("server exited")?;
            if let Some(at) = line.find("#claim=") {
                claim = Some(line[at + 7..].trim().to_owned());
            }
            if line.contains("listening on") && claim.is_some() {
                // The claim link is printed after "listening on".
            }
            if claim.is_some() {
                break;
            }
        }
        // Drain the rest in the background.
        tokio::spawn(async move { while rx.recv().await.is_some() {} });
        let addr: SocketAddr = format!("127.0.0.1:{port}").parse()?;
        // Wait until it accepts.
        for _ in 0..100 {
            if tokio::net::TcpStream::connect(addr).await.is_ok() {
                return Ok(Srv {
                    addr,
                    voice_port,
                    claim: claim.unwrap(),
                    pid,
                    log,
                    dir,
                    child,
                });
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        bail!("server does not accept connections")
    }

    pub fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    pub fn log_bytes(&self) -> u64 {
        std::fs::metadata(&self.log).map(|m| m.len()).unwrap_or(0)
    }

    pub fn log_lines(&self) -> usize {
        std::fs::read_to_string(&self.log)
            .map(|s| s.lines().count())
            .unwrap_or(0)
    }

    pub fn log_tail_from(&self, byte: u64) -> String {
        let all = std::fs::read(&self.log).unwrap_or_default();
        String::from_utf8_lossy(&all[(byte as usize).min(all.len())..]).into_owned()
    }

    pub fn sample(&self) -> Sample {
        Sample::of(self.pid)
    }

    pub async fn stop(mut self) {
        let _ = self.child.start_kill();
        let _ = self.child.wait().await;
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Sample {
    pub rss_kb: u64,
    pub cpu_ticks: u64,
    pub threads: u64,
    pub fds: u64,
}

impl Sample {
    pub fn of(pid: u32) -> Sample {
        let status = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
        let field = |name: &str| {
            status
                .lines()
                .find(|l| l.starts_with(name))
                .and_then(|l| l.split_whitespace().nth(1))
                .and_then(|v| v.parse().ok())
                .unwrap_or(0)
        };
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
        // Fields after the command name, which is in parentheses.
        let rest = stat.rsplit_once(')').map(|(_, r)| r).unwrap_or("");
        let f: Vec<&str> = rest.split_whitespace().collect();
        let ticks = |i: usize| f.get(i).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
        // utime is field 14, stime 15; after ')' the state is index 0 (field 3).
        let cpu_ticks = ticks(11) + ticks(12);
        let fds = std::fs::read_dir(format!("/proc/{pid}/fd"))
            .map(|d| d.count() as u64)
            .unwrap_or(0);
        Sample {
            rss_kb: field("VmRSS:"),
            cpu_ticks,
            threads: field("Threads:"),
            fds,
        }
    }
}

/// Samples a process every half second until stopped.
#[derive(Clone)]
pub struct Monitor {
    pub series: Arc<Mutex<Vec<(f64, Sample)>>>,
    stop: Arc<std::sync::atomic::AtomicBool>,
}

impl Monitor {
    pub fn start(pid: u32) -> Monitor {
        let series = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (s, st) = (series.clone(), stop.clone());
        std::thread::spawn(move || {
            let t0 = Instant::now();
            while !st.load(std::sync::atomic::Ordering::Relaxed) {
                s.lock()
                    .unwrap()
                    .push((t0.elapsed().as_secs_f64(), Sample::of(pid)));
                std::thread::sleep(Duration::from_millis(500));
            }
        });
        Monitor { series, stop }
    }

    /// Peak RSS (MB), mean CPU (% of one core), peak threads, peak fds.
    pub fn finish(self) -> Usage {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        let s = self.series.lock().unwrap().clone();
        Usage::of(&s)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Usage {
    pub rss_start_mb: f64,
    pub rss_peak_mb: f64,
    pub rss_end_mb: f64,
    pub cpu_mean_pct: f64,
    pub cpu_peak_pct: f64,
    pub threads_peak: u64,
    pub fds_peak: u64,
    /// RSS over time, every five seconds: (seconds, MB).
    pub rss_curve: Vec<(f64, f64)>,
}

impl Usage {
    fn of(s: &[(f64, Sample)]) -> Usage {
        if s.len() < 2 {
            return Usage::default();
        }
        let hz = 100.0;
        let (t0, a) = s[0];
        let (t1, b) = s[s.len() - 1];
        let mean = (b.cpu_ticks.saturating_sub(a.cpu_ticks)) as f64 / hz / (t1 - t0) * 100.0;
        let mut peak: f64 = 0.0;
        for w in s.windows(4) {
            let dt = w[3].0 - w[0].0;
            let d = w[3].1.cpu_ticks.saturating_sub(w[0].1.cpu_ticks) as f64 / hz;
            peak = peak.max(d / dt * 100.0);
        }
        let mut curve = Vec::new();
        let mut next = 0.0;
        for (t, x) in s {
            if *t >= next {
                curve.push((t.round(), x.rss_kb as f64 / 1024.0));
                next += 5.0;
            }
        }
        Usage {
            rss_start_mb: a.rss_kb as f64 / 1024.0,
            rss_peak_mb: s.iter().map(|x| x.1.rss_kb).max().unwrap_or(0) as f64 / 1024.0,
            rss_end_mb: b.rss_kb as f64 / 1024.0,
            cpu_mean_pct: mean,
            cpu_peak_pct: peak,
            threads_peak: s.iter().map(|x| x.1.threads).max().unwrap_or(0),
            fds_peak: s.iter().map(|x| x.1.fds).max().unwrap_or(0),
            rss_curve: curve,
        }
    }
}
