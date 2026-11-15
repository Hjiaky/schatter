//! Schatter server library. The binary in `main.rs` is a thin wrapper so that
//! tests can run a whole server in-process.

pub mod app;
pub mod auth;
pub mod config;
pub mod db;
pub mod proto;
pub mod voice;
pub mod web;
pub mod ws;

use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::{Context, Result};
use tokio::net::TcpListener;
use tokio::sync::mpsc;

use crate::app::App;
use crate::auth::ServerKey;
use crate::config::Config;
use crate::db::Db;
use crate::proto::ChannelKind;

/// A server that is bound and ready to [`serve`](Server::serve).
pub struct Server {
    pub app: Arc<App>,
    /// The actual HTTP address (relevant when the port was 0).
    pub addr: SocketAddr,
    /// Present until someone has claimed ownership of the server.
    pub claim_token: Option<String>,
    listener: TcpListener,
}

impl Server {
    pub async fn bind(cfg: Config) -> Result<Self> {
        std::fs::create_dir_all(&cfg.data_dir)
            .with_context(|| format!("creating data directory {}", cfg.data_dir.display()))?;
        let db = Db::open(&cfg.data_dir.join("schatter.db"))?;

        // First start: create the server identity and some channels.
        let key = match db.meta("server_key")? {
            Some(secret) => {
                ServerKey::from_secret_hex(&secret).context("stored server key is corrupt")?
            }
            None => {
                let key = ServerKey::generate();
                db.set_meta("server_key", &key.secret_hex())?;
                db.insert_channel(&auth::random_hex::<12>(), "general", ChannelKind::Text)?;
                db.insert_channel(&auth::random_hex::<12>(), "Lounge", ChannelKind::Voice)?;
                key
            }
        };
        let name = match db.meta("server_name")? {
            Some(name) => name,
            None => {
                let name = cfg.name.clone().unwrap_or_else(|| "Schatter".to_owned());
                db.set_meta("server_name", &name)?;
                name
            }
        };
        let claim_token = if db.has_owner()? {
            None
        } else {
            Some(match db.meta("claim_token")? {
                Some(token) => token,
                None => {
                    let token = auth::random_code();
                    db.set_meta("claim_token", &token)?;
                    token
                }
            })
        };

        let listener = TcpListener::bind(cfg.listen)
            .await
            .with_context(|| format!("binding {}", cfg.listen))?;
        let addr = listener.local_addr()?;

        let (voice_tx, mut voice_rx) = mpsc::unbounded_channel();
        let voice = voice::start(
            cfg.voice_port.unwrap_or(addr.port()),
            voice::candidate_ips(&cfg.voice_ip),
            voice_tx,
        )
        .await?;

        let app = Arc::new(App::new(cfg, db, key, name, voice));

        let relay = app.clone();
        tokio::spawn(async move {
            while let Some(event) = voice_rx.recv().await {
                relay.on_voice_event(event);
            }
        });

        Ok(Self {
            app,
            addr,
            claim_token,
            listener,
        })
    }

    /// Serves until `shutdown` resolves.
    pub async fn serve(self, shutdown: impl Future<Output = ()> + Send + 'static) -> Result<()> {
        let app = self.app.clone();
        axum::serve(self.listener, web::router(self.app))
            .with_graceful_shutdown(async move {
                shutdown.await;
                app.shutdown();
            })
            .await?;
        Ok(())
    }
}
