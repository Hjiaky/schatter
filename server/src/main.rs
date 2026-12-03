use anyhow::Result;
use clap::Parser;
use schatter_server::Server;
use schatter_server::config::{Config, TlsMode};
use tracing::{info, warn};

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                // rustls reports every malformed handshake, which anyone
                // can send as often as they can connect.
                .unwrap_or_else(|_| "info,str0m=warn,rustls=error".into()),
        )
        // If the log cannot be written (its reader is gone), that is no
        // reason to write about it, to the same place, and fall over it.
        .log_internal_errors(false)
        .init();

    // Whatever this process creates (the database and its journal, the
    // certificate and its key, uploads, backups) is for its own user only,
    // also inside a data directory that others can list.
    #[cfg(unix)]
    // SAFETY: only sets a number of the process; nothing reads it but the
    // kernel, when a file is created.
    #[allow(unsafe_code)]
    unsafe {
        libc::umask(0o077);
    }

    let cfg = Config::parse().checked()?;
    if cfg.reset_owner {
        let token = schatter_server::reset_owner(&cfg)?;
        let base = cfg.base_url(cfg.listen_addr());
        println!("Whoever opens this link becomes the owner of the server:");
        println!("    {base}/#claim={token}");
        println!("The previous owner becomes an admin. The link works once.");
        return Ok(());
    }
    let server = Server::bind(cfg).await?;
    let base = server.app.cfg.base_url(server.addr);

    info!(
        "Schatter {} — server id {}",
        env!("CARGO_PKG_VERSION"),
        server.app.key.id()
    );
    info!("listening on {} (open {base} in a browser)", server.addr);
    if let Some(token) = &server.claim_token {
        info!("this server has no owner yet. Open this link to claim it:");
        info!("    {base}/#claim={token}");
    }

    let cfg = &server.app.cfg;
    for warning in cfg.warnings() {
        warn!("{warning}");
    }
    if cfg.tls_mode() == TlsMode::Off && cfg.public_url.is_none() && !server.addr.ip().is_loopback()
    {
        warn!(
            "HTTPS is off and no --public-url is set: unless a TLS proxy sits in front, \
             everything except voice travels unencrypted. Use --domain for built-in HTTPS."
        );
    } else if cfg.public_host().is_none() {
        warn!(
            "no --domain or --public-url is set, so logins are not tied to this server's \
             address. Set one of them before inviting people."
        );
    }

    server
        .serve(async {
            stop_signal().await;
            info!("shutting down");
        })
        .await
}

/// Ctrl-C, or the SIGTERM a service manager or `docker stop` sends.
async fn stop_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut term) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = term.recv() => {}
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}
