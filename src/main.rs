use anyhow::Result;
use clap::Parser;
use nyan_desk_service::config::{CliArgs, ServerConfig};
use nyan_desk_service::start_service;
use std::path::PathBuf;
use tracing::info;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<()> {
    let args = CliArgs::parse();

    if args.init_config {
        let target = args
            .config
            .clone()
            .unwrap_or_else(|| PathBuf::from("config.toml"));
        if target.exists() {
            anyhow::bail!(
                "Config file already exists at {} (remove it first or specify another path with --config)",
                target.display()
            );
        }
        ServerConfig::write_default_toml(&target)?;
        println!("Generated default TOML config at {}", target.display());
        return Ok(());
    }

    let loaded = ServerConfig::load_with_auto_init(&args)?;
    let cfg = loaded.config;

    let env_filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(&cfg.log_level));
    tracing_subscriber::fmt()
        .with_env_filter(env_filter)
        .with_target(false)
        .compact()
        .init();

    if let Some(ref cfg_path) = cfg.config_file_path {
        if loaded.created_default_config {
            info!(
                config_file = %cfg_path.display(),
                "Generated default TOML configuration file on first startup"
            );
        } else {
            info!(config_file = %cfg_path.display(), "Loaded TOML configuration file");
        }
    }
    info!(database = %cfg.database_path, "Using SQLite database storage");

    let service = start_service(cfg).await?;

    info!("Press Ctrl+C to shut down Nyan-Desk-Service gracefully");
    tokio::signal::ctrl_c().await?;
    info!("Shutdown signal received, stopping services...");
    service.shutdown().await;
    info!("Nyan-Desk-Service exited cleanly");
    Ok(())
}
