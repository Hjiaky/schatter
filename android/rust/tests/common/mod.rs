//! A real server in this process, and the engine as Kotlin uses it: JSON in,
//! JSON out.
#![allow(dead_code)]

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use clap::Parser;
use schatter_android::{Config, Engine};
use schatter_server::{Server, config::Config as ServerConfig};
use serde_json::{Value, json};

pub struct TestServer {
    pub url: String,
    pub claim: String,
    /// The server itself: what is put into its database was always there.
    pub app: Arc<schatter_server::app::App>,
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
    let server = Server::bind(ServerConfig::parse_from(usual.iter().chain(more)))
        .await
        .unwrap();
    let url = format!("http://{}", server.addr);
    let claim = server.claim_token.clone().unwrap();
    let app = server.app.clone();
    tokio::spawn(server.serve(std::future::pending()));
    TestServer {
        url,
        claim,
        app,
        dir,
    }
}

/// The app without its window.
pub struct App {
    pub engine: Arc<Engine>,
    pub id: String,
    pub secret: String,
    /// Updates nobody asked about yet.
    seen: Vec<Value>,
    /// The logs told, by channel, kept up as Kotlin keeps them.
    logs: HashMap<String, Value>,
    /// What was told last of the encrypted channels.
    pub encrypted: Value,
    cache: tempfile::TempDir,
}

impl App {
    pub fn start(name: &str) -> App {
        Self::with(name, |_| {})
    }

    /// The same, started with what `change` makes of the config.
    pub fn with(name: &str, change: impl FnOnce(&mut Config)) -> App {
        let own = schatter_android::pure::identity_new(name);
        let cache = tempfile::tempdir().unwrap();
        let config = json!({
            "identities": [{ "secret": own["secret"], "name": name }],
            "servers": [],
            "cache": cache.path(),
        });
        let mut config = serde_json::from_value(config).unwrap();
        change(&mut config);
        let engine = Engine::start(config).unwrap();
        App {
            engine: Arc::new(engine),
            id: own["id"].as_str().unwrap().to_owned(),
            secret: own["secret"].as_str().unwrap().to_owned(),
            seen: Vec::new(),
            logs: HashMap::new(),
            encrypted: Value::Null,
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

    /// Updates nobody asked about yet.
    pub fn seen(&self) -> &[Value] {
        &self.seen
    }

    /// Lets go of the updates nobody asked about: from here on, only news.
    pub fn forget(&mut self) {
        self.seen.clear();
    }

    /// The same of what was told of the encrypted channels ([`App::encrypted`]).
    pub fn forget_encrypted(&mut self) {
        for u in &mut self.seen {
            if let Some(all) = u.as_object_mut() {
                all.remove("encrypted");
            }
        }
    }

    /// The first update for which `pick` holds, among those not asked about
    /// yet and those still to come.
    pub async fn wait(&mut self, what: &str, pick: impl FnMut(&Value) -> bool) -> Value {
        self.wait_within(Duration::from_secs(10), what, pick).await
    }

    /// The same for what is a lot of work in a build for tests, and takes
    /// a busy machine longer.
    pub async fn wait_within(
        &mut self,
        most: Duration,
        what: &str,
        mut pick: impl FnMut(&Value) -> bool,
    ) -> Value {
        if let Some(at) = self.seen.iter().position(&mut pick) {
            return self.seen.remove(at);
        }
        let until = Instant::now() + most;
        while Instant::now() < until {
            let engine = self.engine.clone();
            let next = tokio::task::spawn_blocking(move || engine.next(Duration::from_millis(100)))
                .await
                .unwrap();
            if let Some(text) = next {
                let update = self.whole(serde_json::from_str(&text).unwrap());
                if update["encrypted"].is_object() {
                    self.encrypted = update["encrypted"].clone();
                }
                if pick(&update) {
                    return update;
                }
                self.seen.push(update);
            }
        }
        panic!("no {what}; saw {:#?}", self.seen);
    }

    /// An update of a log that says only what changed as one that says all
    /// of it (`"t": "log"`), so that a test asks one question; `changes`
    /// is what was told. Panics where the two sides would hold different
    /// messages.
    fn whole(&mut self, update: Value) -> Value {
        let Some(channel) = update["channel"].as_str().map(str::to_owned) else {
            return update;
        };
        if update["area"] != "chat" || !matches!(update["t"].as_str(), Some("log" | "changes")) {
            return update;
        }
        let mut log = update.clone();
        if update["t"] == "changes" {
            let held = &self.logs[&channel]["messages"];
            let gone = update["gone"].as_array().unwrap();
            let mut messages: Vec<Value> = held.as_array().unwrap().clone();
            messages.retain(|m| !gone.contains(&m["id"]));
            let at = update["at"].as_array().unwrap();
            for (at, m) in at.iter().zip(update["messages"].as_array().unwrap()) {
                let at = usize::try_from(at.as_u64().unwrap()).unwrap();
                match messages.get_mut(at) {
                    Some(there) if there["id"] == m["id"] => *there = m.clone(),
                    _ => messages.insert(at, m.clone()),
                }
            }
            assert_eq!(messages.len() as u64, update["total"].as_u64().unwrap());
            log["t"] = json!("log");
            log["messages"] = json!(messages);
            log["changes"] = update;
        }
        self.logs.insert(channel, log.clone());
        log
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
