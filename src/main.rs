use anyhow::Result;
use clap::Parser;
use nyan_desk_service::config::{CliArgs, ServerConfig};
use nyan_desk_service::start_service;
use tracing::info;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<()> {
    let args = CliArgs::parse();

    let env_filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(&args.log_level));
    tracing_subscriber::fmt()
        .with_env_filter(env_filter)
        .with_target(false)
        .compact()
        .init();

    let cfg = ServerConfig::load(&args)?;
    let service = start_service(cfg).await?;

    info!("Press Ctrl+C to shut down Nyan-Desk-Service gracefully");
    tokio::signal::ctrl_c().await?;
    info!("Shutdown signal received, stopping services...");
    service.shutdown().await;
    info!("Nyan-Desk-Service exited cleanly");
    Ok(())
}
