//! A real server in this process, and the engine as Kotlin uses it: JSON in,
//! JSON out.
#![allow(dead_code)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use clap::Parser;
use schatter_android::Engine;
use schatter_server::{Server, config::Config};
use serde_json::{Value, json};

pub struct TestServer {
    pub url: String,
    pub claim: String,
    /// Where it keeps what it is sent.
    pub dir: tempfile::TempDir,
}

pub async fn server() -> TestServer {
    server_with(&[]).await
}

/// [`server`] with more of its settings.
pub async fn server_with(more: &[&str]) -> TestServer {
    let dir = tempfile::tempdir().unwrap();
    let data = format!("--data-dir={}", dir.path().display());
    let usual = [
        "schatter",
        "--listen=127.0.0.1:0",
        "--voice-port=0",
        "--voice-ip=127.0.0.1",
        "--guest-mode=off",
        &data,
    ];
    let server = Server::bind(Config::parse_from(usual.iter().chain(more)))
        .await
        .unwrap();
    let url = format!("http://{}", server.addr);
    let claim = server.claim_token.clone().unwrap();
    tokio::spawn(server.serve(std::future::pending()));
    TestServer { url, claim, dir }
}

/// The app without its window.
pub struct App {
    pub engine: Arc<Engine>,
    pub id: String,
    /// Updates nobody asked about yet.
    seen: Vec<Value>,
    cache: tempfile::TempDir,
}

impl App {
    pub fn start(name: &str) -> App {
        let own = schatter_android::pure::identity_new(name);
        let cache = tempfile::tempdir().unwrap();
        let config = json!({
            "identities": [{ "secret": own["secret"], "name": name }],
            "servers": [],
            "cache": cache.path(),
        });
        let engine = Engine::start(serde_json::from_value(config).unwrap()).unwrap();
        App {
            engine: Arc::new(engine),
            id: own["id"].as_str().unwrap().to_owned(),
            seen: Vec::new(),
            cache,
        }
    }

    /// The folder the engine may keep things in.
    pub fn cache(&self) -> &std::path::Path {
        self.cache.path()
    }

    /// Exactly what Kotlin sends.
    pub fn send(&self, cmd: Value) {
        self.engine
            .send(serde_json::from_value(cmd.clone()).unwrap_or_else(|e| panic!("{cmd}: {e}")));
    }

    /// The first update for which `pick` holds, among those not asked about
    /// yet and those still to come.
    pub async fn wait(&mut self, what: &str, mut pick: impl FnMut(&Value) -> bool) -> Value {
        if let Some(at) = self.seen.iter().position(&mut pick) {
            return self.seen.remove(at);
        }
        let until = Instant::now() + Duration::from_secs(10);
        while Instant::now() < until {
            let engine = self.engine.clone();
            let next = tokio::task::spawn_blocking(move || engine.next(Duration::from_millis(100)))
                .await
                .unwrap();
            if let Some(text) = next {
                let update: Value = serde_json::from_str(&text).unwrap();
                if pick(&update) {
                    return update;
                }
                self.seen.push(update);
            }
        }
        panic!("no {what}; saw {:#?}", self.seen);
    }

    /// Joins, and gives the id of the channel `general`.
    pub async fn join(&mut self, server: &TestServer, how: (&str, &str)) -> String {
        self.send(json!({ "area": "server", "t": "add", "address": server.url, how.0: how.1 }));
        self.wait("login", |u| u["t"] == "status" && u["status"] == "ready")
            .await;
        let state = self
            .wait("channels", |u| {
                u["t"] == "state" && u["channels"].is_array()
            })
            .await;
        let general = state["channels"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == "general")
            .unwrap();
        general["id"].as_str().unwrap().to_owned()
    }

    /// An invite to where this one is, made as an admin makes it.
    pub async fn invite(&mut self, server: &TestServer) -> String {
        self.send(json!({ "area": "server", "t": "act", "server": server.url,
            "action": { "k": "invite_create" } }));
        let made = self.wait("invite", |u| u["frame"]["t"] == "invite").await;
        made["frame"]["code"].as_str().unwrap().to_owned()
    }
}
