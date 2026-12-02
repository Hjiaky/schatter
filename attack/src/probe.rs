//! An honest member, from 127.0.0.1, doing what a person does while the
//! attack runs: opening a channel's history four times a second, writing
//! once a second, and logging in again every five seconds. Each answer is
//! timed from the frame going out to the answer coming in.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

use crate::client::{Client, Identity, pct};

#[derive(Default, Debug, Clone)]
pub struct Latency {
    pub history_ms: Vec<f64>,
    pub send_ms: Vec<f64>,
    pub login_ms: Vec<f64>,
    /// Requests that got no answer within 10 s, or a refusal.
    pub lost: usize,
    pub refused: usize,
}

impl Latency {
    pub fn summary(&self) -> String {
        let s = |v: &[f64]| {
            let mut v = v.to_vec();
            v.sort_by(|a, b| a.partial_cmp(b).unwrap());
            format!(
                "{:.1}/{:.1} ms (n={})",
                pct(&v, 0.5),
                pct(&v, 0.99),
                v.len()
            )
        };
        format!(
            "history p50/p99 {}; send {}; login {}; lost {}, refused {}",
            s(&self.history_ms),
            s(&self.send_ms),
            s(&self.login_ms),
            self.lost,
            self.refused
        )
    }

    /// All requests together, p50 and p99.
    pub fn all(&self) -> (f64, f64) {
        let mut v: Vec<f64> = self
            .history_ms
            .iter()
            .chain(&self.send_ms)
            .copied()
            .collect();
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        (pct(&v, 0.5), pct(&v, 0.99))
    }

    pub fn login(&self) -> (f64, f64) {
        let mut v = self.login_ms.clone();
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        (pct(&v, 0.5), pct(&v, 0.99))
    }
}

pub struct Probe {
    stop: Arc<AtomicBool>,
    task: tokio::task::JoinHandle<Latency>,
}

impl Probe {
    pub fn start(addr: SocketAddr, me: Identity, channel: String) -> Probe {
        let stop = Arc::new(AtomicBool::new(false));
        let s = stop.clone();
        let task = tokio::spawn(async move { run(addr, me, channel, s).await });
        Probe { stop, task }
    }

    pub async fn finish(self) -> Latency {
        self.stop.store(true, Ordering::Relaxed);
        self.task.await.unwrap_or_default()
    }
}

async fn run(addr: SocketAddr, me: Identity, channel: String, stop: Arc<AtomicBool>) -> Latency {
    let mut lat = Latency::default();
    let mut c = match Client::login(addr, &me, None, None).await {
        Ok(c) => c,
        Err(e) => {
            eprintln!("probe could not log in: {e:#}");
            lat.lost += 1;
            return lat;
        }
    };
    let mut tick = tokio::time::interval(Duration::from_millis(250));
    let mut n = 0u64;
    let mut history: Option<Instant> = None;
    let mut sent: HashMap<String, Instant> = HashMap::new();
    let mut login: Option<tokio::task::JoinHandle<Option<f64>>> = None;
    loop {
        tokio::select! {
            _ = tick.tick() => {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                n += 1;
                // Anything waiting longer than 10 s is lost.
                if history.is_some_and(|t| t.elapsed() > Duration::from_secs(10)) {
                    history = None;
                    lat.lost += 1;
                }
                let before = sent.len();
                sent.retain(|_, t| t.elapsed() < Duration::from_secs(10));
                lat.lost += before - sent.len();
                if history.is_none() {
                    let _ = c.send(&json!({"t": "history", "channel": channel, "limit": 50})).await;
                    history = Some(Instant::now());
                }
                if n % 4 == 0 {
                    let (id, v) = c.msg(&channel, "honest member, checking in");
                    let _ = c.send(&v).await;
                    sent.insert(id, Instant::now());
                }
                if n % 20 == 0 {
                    if let Some(h) = login.take() {
                        if h.is_finished() {
                            match h.await.ok().flatten() {
                                Some(ms) => lat.login_ms.push(ms),
                                None => lat.lost += 1,
                            }
                        } else {
                            login = Some(h);
                        }
                    }
                    if login.is_none() {
                        let me = me.clone();
                        login = Some(tokio::spawn(async move {
                            let t = Instant::now();
                            let c = tokio::time::timeout(
                                Duration::from_secs(10),
                                Client::login(addr, &me, None, None),
                            )
                            .await
                            .ok()?
                            .ok()?;
                            let ms = t.elapsed().as_secs_f64() * 1000.0;
                            c.close().await;
                            Some(ms)
                        }));
                    }
                }
            }
            frame = c.ws.next() => {
                let Some(Ok(frame)) = frame else {
                    eprintln!("probe connection closed");
                    lat.lost += 1;
                    break;
                };
                let Message::Text(text) = frame else { continue };
                let Ok(v) = serde_json::from_str::<Value>(text.as_str()) else { continue };
                match v["t"].as_str() {
                    Some("history") => {
                        if let Some(t) = history.take() {
                            lat.history_ms.push(t.elapsed().as_secs_f64() * 1000.0);
                        }
                    }
                    Some("message") => {
                        if let Some(id) = v["m"]["id"].as_str()
                            && let Some(t) = sent.remove(id)
                        {
                            lat.send_ms.push(t.elapsed().as_secs_f64() * 1000.0);
                        }
                    }
                    Some("error") => {
                        lat.refused += 1;
                        if let Some(r) = v["ref"].as_str() {
                            sent.remove(r);
                        } else {
                            history = None;
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    if let Some(h) = login
        && let Ok(Some(ms)) = h.await
    {
        lat.login_ms.push(ms);
    }
    c.close().await;
    lat
}
