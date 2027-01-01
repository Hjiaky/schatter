//! Schatter server library. The binary in `main.rs` is a thin wrapper so that
//! tests can run a whole server in-process.

pub mod app;
pub mod auth;
pub mod budget;
pub mod cases;
pub mod config;
pub mod db;
pub mod desktop;
pub mod ephemeral;
pub mod files;
pub mod layers;
pub mod limits;
pub mod media;
pub mod proto;
pub mod rooms;
pub mod tables;
pub mod tls;
pub mod voice;
pub mod web;
pub mod ws;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use axum_server::accept::DefaultAcceptor;
use axum_server::tls_rustls::RustlsAcceptor;
use hyper_util::rt::TokioTimer;
use tokio::net::TcpListener;
use tokio::sync::mpsc;

use crate::app::App;
use crate::auth::ServerKey;
use crate::config::Config;
use crate::db::Db;
use crate::limits::Limited;

const HEADER_TIMEOUT: Duration = Duration::from_secs(10);

/// Creates the data directory readable by the server's user only. An
/// existing directory is left as its owner set it up.
fn create_private_dir(path: &std::path::Path) -> std::io::Result<()> {
    if path.exists() {
        return Ok(());
    }
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path)
}

fn restrict_to_owner(path: &std::path::Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// A server that is bound and ready to [`serve`](Server::serve).
pub struct Server {
    pub app: Arc<App>,
    /// The actual HTTP address (relevant when the port was 0).
    pub addr: SocketAddr,
    /// Present until someone has claimed ownership of the server.
    pub claim_token: Option<String>,
    listener: TcpListener,
    tls: tls::Tls,
    /// Held for as long as the server lives ([`lock_data_dir`]).
    _lock: std::fs::File,
}

/// Takes the data directory for this process: a lock on `schatter.lock` in
/// it, which the system lets go of when the process ends, however it ends.
fn lock_data_dir(dir: &std::path::Path) -> Result<std::fs::File> {
    let path = dir.join("schatter.lock");
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .with_context(|| format!("opening {}", path.display()))?;
    restrict_to_owner(&path)?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(std::fs::TryLockError::WouldBlock) => anyhow::bail!(
            "another Schatter server is running on the data directory {}: \
             stop it first, or give this one its own directory",
            dir.display()
        ),
        Err(std::fs::TryLockError::Error(e)) => {
            Err(e).with_context(|| format!("locking {}", path.display()))
        }
    }
}

/// For a server whose owner lost their key: writes a new claim token and
/// returns it. Whoever presents it becomes the owner. Needs nothing but
/// the data directory, and works while the server is running.
pub fn reset_owner(cfg: &Config) -> Result<String> {
    let db_path = cfg.data_dir.join("schatter.db");
    anyhow::ensure!(
        db_path.exists(),
        "no database at {}: nothing to reset",
        db_path.display()
    );
    let db = Db::open(&db_path)?;
    new_claim(&db)
}

/// How long a claim link works. Whoever holds it becomes the owner, and it
/// stands in the log of every start: it should not outlive the day it was
/// made for.
pub const CLAIM_LIFETIME_MS: i64 = 24 * 3_600_000;

fn new_claim(db: &Db) -> Result<String> {
    let token = auth::random_code();
    db.set_meta("claim_token", &token)?;
    db.set_meta("claim_token_at", &db::now_ms().to_string())?;
    Ok(token)
}

/// Whether the claim token, if there is one, is young enough to be used.
/// One from before tokens had a date starts its day now.
pub fn claim_is_fresh(db: &Db) -> Result<bool> {
    match db.meta("claim_token_at")? {
        Some(at) => {
            let at: i64 = at.parse().unwrap_or(0);
            Ok(db::now_ms().saturating_sub(at) < CLAIM_LIFETIME_MS)
        }
        None => {
            db.set_meta("claim_token_at", &db::now_ms().to_string())?;
            Ok(true)
        }
    }
}

/// Says so if other users of the machine can look into the data directory.
/// What the server creates in it is private either way, but a directory
/// someone made beforehand keeps the mode they gave it.
fn warn_if_shared(dir: &std::path::Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = std::fs::metadata(dir) {
            let mode = meta.permissions().mode() & 0o777;
            if mode & 0o077 != 0 {
                tracing::warn!(
                    "the data directory {} is open to other users of this machine (mode {mode:o}). \
                     It holds the server's key and every message: chmod 700 it.",
                    dir.display()
                );
            }
        }
    }
    #[cfg(not(unix))]
    let _ = dir;
}

impl Server {
    pub async fn bind(cfg: Config) -> Result<Self> {
        let mut cfg = cfg.checked()?;
        create_private_dir(&cfg.data_dir)
            .with_context(|| format!("creating data directory {}", cfg.data_dir.display()))?;
        warn_if_shared(&cfg.data_dir);
        // One server a data directory, and before the database is opened:
        // opening it migrates it, which a server already running on it
        // does not survive, and two servers would each sweep away what the
        // other is storing (R2-33-3).
        let lock = lock_data_dir(&cfg.data_dir)?;
        let db_path = cfg.data_dir.join("schatter.db");
        let db = Db::open(&db_path)?;
        // The database holds the server's private key and every message,
        // and so does the journal SQLite keeps next to it.
        restrict_to_owner(&db_path)?;
        for beside in ["-wal", "-shm"] {
            let mut name = db_path.clone().into_os_string();
            name.push(beside);
            let path = std::path::PathBuf::from(name);
            if path.exists() {
                restrict_to_owner(&path)?;
            }
        }
        let files = files::Store::open(&cfg.data_dir).context("opening the file store")?;
        // A database with no server key is a new one. Next to stored
        // files it is not the database of this data directory: an empty
        // file, or a copy made while the server ran, without its journal.
        // Going on would make a new server of it and sweep every upload
        // away as named by nothing (R2-33-1).
        let known = db.meta("server_key")?.is_some();
        if !known && files.holds_files().context("looking into the file store")? {
            anyhow::bail!(
                "the database {} is empty, but {} holds uploaded files: this is not the \
                 database they belong to. Put the right schatter.db back (with its \
                 schatter.db-wal, if it was copied while the server ran), or move the \
                 files directory away to start a new server. No file was removed.",
                db_path.display(),
                cfg.data_dir.join("files").display()
            );
        }
        match files.sweep(&db) {
            Ok(files::Swept::Removed(0, _)) => {}
            Ok(files::Swept::Removed(n, bytes)) => tracing::warn!(
                "removed {n} stored files ({bytes} bytes) that no upload names, \
                 left by an earlier run that stopped part way"
            ),
            Ok(files::Swept::NotOurs { unnamed, stored }) => tracing::error!(
                "{unnamed} of the {stored} stored files are named by no upload in {}: \
                 this looks like another database than the one they belong to. \
                 None was removed, and none of them can be downloaded.",
                db_path.display()
            ),
            Err(e) => tracing::warn!("looking for stored files no upload names: {e}"),
        }

        // First start: create the server identity and some channels.
        let key = match db.meta("server_key")? {
            Some(secret) => {
                ServerKey::from_secret_hex(&secret).context("stored server key is corrupt")?
            }
            None => {
                let key = ServerKey::generate();
                db.found_server(&key.secret_hex(), cfg.guest_mode)?;
                key
            }
        };
        let name = match db.meta("server_name")? {
            Some(name) if !name.is_empty() => name,
            _ => {
                let name = cfg.name.clone().unwrap_or_else(|| "Schatter".to_owned());
                db.set_meta("server_name", &name)?;
                name
            }
        };
        // A claim token exists while the server has no owner, and after
        // --reset-owner until someone uses it.
        // It is good for a day. One that was left lying is replaced at
        // the next start, which prints the new one.
        let claim_token = match db.meta("claim_token")? {
            Some(token) if claim_is_fresh(&db)? => Some(token),
            // Left over from --reset-owner and never used: it is gone, and
            // so is the offer. A server that has an owner makes no new link
            // by itself, or every start would print one for the taking.
            Some(_) if db.has_owner()? => {
                db.delete_meta("claim_token")?;
                None
            }
            None if db.has_owner()? => None,
            _ => Some(new_claim(&db)?),
        };
        let member_invites = db.meta("invites_by")?.as_deref() == Some("member");
        let guests_on = db.meta(app::GUESTS_SETTING)?.as_deref() == Some("on");

        let listen = cfg.listen_addr();
        let listener = TcpListener::bind(listen)
            .await
            .with_context(|| format!("binding {listen}"))?;
        let addr = listener.local_addr()?;
        let tls = tls::setup(&cfg)?;
        // With a domain we know our public address, which also binds logins
        // to it.
        if cfg.public_url.is_none() && !cfg.domain.is_empty() {
            cfg.public_url = Some(cfg.base_url(addr));
        }

        let (voice_tx, mut voice_rx) = mpsc::unbounded_channel();
        let voice = voice::start(
            cfg.voice_port.unwrap_or(addr.port()),
            voice::candidate_ips(&cfg.voice_ip),
            voice::Rates {
                screen: f64::from(cfg.screen_max_mbit.max(1)) * 125_000.0,
                camera: f64::from(cfg.camera_kbit()) * 125.0,
            },
            voice_tx,
        )
        .await?;

        let app = Arc::new(App::new(
            cfg,
            db,
            files,
            key,
            name,
            member_invites,
            guests_on,
            voice,
        ));

        let relay = app.clone();
        tokio::spawn(async move {
            while let Some(event) = voice_rx.recv().await {
                // This loop is all that carries answers and offers to the
                // clients: whatever one event runs into, the next is dealt
                // with.
                let _turn = relay.turn().await;
                let dealt = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    relay.on_voice_event(event)
                }));
                if dealt.is_err() {
                    tracing::error!("a voice event could not be passed on");
                }
            }
        });

        // Files of ephemeral messages that stopped moving are let go, so
        // their recipients stop waiting and their senders' places free up.
        let relays = app.clone();
        tokio::spawn(async move {
            let mut every = tokio::time::interval(Duration::from_secs(5));
            loop {
                every.tick().await;
                let swept = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    relays.eph_sweep();
                }));
                if swept.is_err() {
                    tracing::error!("the sweep of ephemeral transfers did not finish");
                }
            }
        });

        // Time in voice is counted towards cases (`cases.rs`), in turn
        // with the requests.
        let counting = app.clone();
        tokio::spawn(async move {
            let mut every = tokio::time::interval(cases::TICK);
            every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            let mut last = tokio::time::Instant::now();
            loop {
                every.tick().await;
                let now = tokio::time::Instant::now();
                // A machine that slept, or a server that stood still, did
                // not keep anyone company meanwhile.
                let elapsed = now.duration_since(last).min(cases::TICK * 2);
                last = now;
                let _turn = counting.turn().await;
                let counted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    counting.cases_tick(elapsed, db::now_ms());
                }));
                if counted.is_err() {
                    tracing::error!("counting time in voice did not finish");
                }
            }
        });

        // Whose turn it is in encrypted channels (`rooms.rs`), in turn with
        // the requests; and once an hour what has had its time there.
        if app.cfg.trial_encrypted_channels {
            let turns = app.clone();
            tokio::spawn(async move {
                let mut every = tokio::time::interval(rooms::TICK);
                every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                let mut swept: Option<tokio::time::Instant> = None;
                loop {
                    every.tick().await;
                    let _turn = turns.turn().await;
                    let sweep = swept.is_none_or(|at| at.elapsed() >= Duration::from_secs(3600));
                    let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        if sweep {
                            turns.mls_sweep(db::now_ms());
                        } else {
                            turns.mls_tick();
                        }
                    }));
                    if sweep {
                        swept = Some(tokio::time::Instant::now());
                    }
                    if done.is_err() {
                        tracing::error!("looking after encrypted channels did not finish");
                    }
                }
            });
        }

        // Files their author wanted gone again go when their time is over,
        // in turn with the requests; also those whose time ended while the
        // server was off.
        let ending = app.clone();
        tokio::spawn(async move {
            let mut every = tokio::time::interval(app::EXPIRED_EVERY);
            every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                every.tick().await;
                let _turn = ending.turn().await;
                let swept = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    if let Err(e) = ending.drop_expired_files(db::now_ms()) {
                        tracing::error!("dropping files whose time is over: {e:#}");
                    }
                }));
                if swept.is_err() {
                    tracing::error!("the sweep of files whose time is over did not finish");
                }
            }
        });

        // Uploads nobody attached within a day are forgotten, and tickets
        // nobody finished are let go.
        let sweeper = app.clone();
        tokio::spawn(async move {
            let mut hourly = tokio::time::interval(Duration::from_secs(3600));
            loop {
                hourly.tick().await;
                // An hour that goes wrong is followed by the next.
                let swept = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    sweeper.tickets.expire(&sweeper.files);
                    sweeper.forget_idle_budgets();
                    let before = db::now_ms().saturating_sub(24 * 3_600_000);
                    match sweeper.db.drop_stale_uploads(before) {
                        Ok(gone) => sweeper.files.remove(&sweeper.db, &gone),
                        Err(e) => tracing::error!("dropping stale uploads: {e:#}"),
                    }
                }));
                if swept.is_err() {
                    tracing::error!("the hourly clean-up did not finish");
                }
            }
        });

        Ok(Self {
            app,
            addr,
            claim_token,
            listener,
            tls,
            _lock: lock,
        })
    }

    /// Serves until `shutdown` resolves.
    pub async fn serve(self, shutdown: impl Future<Output = ()> + Send + 'static) -> Result<()> {
        let app = self.app.clone();
        let cfg = &self.app.cfg;

        // Leave some descriptors for the database, voice socket and logs.
        let descriptors = rlimit::increase_nofile_limit(u64::MAX).unwrap_or(1024) as usize;
        let total = cfg
            .connection_cap()
            .min(descriptors.saturating_sub(64))
            .max(16);
        let limits = limits::Limits::new(total, cfg.per_ip_limit(), cfg.per_ip_rate());

        let handle = axum_server::Handle::new();
        let stopper = handle.clone();
        tokio::spawn(async move {
            // Whatever the signal's own code runs into (a log line to a
            // pipe nobody reads anymore), the server still stops.
            use futures_util::FutureExt as _;
            let _ = std::panic::AssertUnwindSafe(shutdown).catch_unwind().await;
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| app.shutdown()));
            stopper.graceful_shutdown(Some(Duration::from_secs(5)));
        });

        let service = web::router(self.app).into_make_service_with_connect_info::<SocketAddr>();
        // HTTP/1.1 only: it is all the app needs (three files and a
        // WebSocket), and it keeps HTTP/2's own denial-of-service surface
        // out of an internet-facing port.
        let mut server = axum_server::from_tcp(self.listener.into_std()?)?
            .handle(handle)
            .http1_only();
        // A client gets this long to send its request headers; connections
        // that open and then stall are closed instead of piling up.
        server
            .http_builder()
            .http1()
            .timer(TokioTimer::new())
            .header_read_timeout(HEADER_TIMEOUT);

        match self.tls {
            tls::Tls::Off => {
                let acceptor = Limited::new(DefaultAcceptor::new(), limits);
                server.acceptor(acceptor).serve(service).await?
            }
            tls::Tls::Static(config) => {
                let acceptor = Limited::new(RustlsAcceptor::new(config), limits);
                server.acceptor(acceptor).serve(service).await?
            }
            tls::Tls::Acme(acceptor) => {
                let acceptor = Limited::new(acceptor, limits);
                server.acceptor(acceptor).serve(service).await?
            }
        }
        Ok(())
    }
}
