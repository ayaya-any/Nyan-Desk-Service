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

    let mut cfg = ServerConfig::load(&args)?;
    if cfg.accounts_file.trim().is_empty() {
        let default_path = args
            .config
            .as_ref()
            .and_then(|p| p.parent())
            .filter(|p| !p.as_os_str().is_empty())
            .map(|dir| dir.join("nyan-accounts.json"))
            .unwrap_or_else(|| std::path::PathBuf::from("nyan-accounts.json"));
        cfg.accounts_file = default_path.to_string_lossy().into_owned();
    }
    let service = start_service(cfg).await?;

    info!("Press Ctrl+C to shut down Nyan-Desk-Service gracefully");
    tokio::signal::ctrl_c().await?;
    info!("Shutdown signal received, stopping services...");
    service.shutdown().await;
    info!("Nyan-Desk-Service exited cleanly");
    Ok(())
}
