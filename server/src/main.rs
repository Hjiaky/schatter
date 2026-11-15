use anyhow::Result;
use clap::Parser;
use schatter_server::Server;
use schatter_server::config::Config;
use tracing::info;

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,str0m=warn".into()),
        )
        .init();

    let cfg = Config::parse();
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

    server
        .serve(async {
            let _ = tokio::signal::ctrl_c().await;
            info!("shutting down");
        })
        .await
}
