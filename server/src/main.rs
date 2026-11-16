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
                .unwrap_or_else(|_| "info,str0m=warn".into()),
        )
        .init();

    let cfg = Config::parse();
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
            let _ = tokio::signal::ctrl_c().await;
            info!("shutting down");
        })
        .await
}
