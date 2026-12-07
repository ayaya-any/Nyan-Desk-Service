use anyhow::{Context, Result};
use clap::Parser;
use serde::{Deserialize, Serialize};
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;

#[derive(Debug, Parser)]
#[command(
    name = "nyan-desk-service",
    version,
    about = "Nyan-Desk Relay, IPv6/IPv4 NAT Hole-Punching, TLS 1.3 & Material 3 Admin Service"
)]
pub struct CliArgs {
    /// Path to optional TOML config file
    #[arg(short, long, env = "NYAN_CONFIG")]
    pub config: Option<PathBuf>,

    /// Bind IP address (default: 0.0.0.0; use :: for IPv6/dual-stack)
    #[arg(long, env = "NYAN_BIND_ADDR")]
    pub bind_addr: Option<IpAddr>,

    /// Signaling TCP/TLS port (default: 19528)
    #[arg(long, env = "NYAN_SIGNAL_PORT")]
    pub signal_port: Option<u16>,

    /// Primary UDP STUN / reflexive probe port (default: 19528)
    #[arg(long, env = "NYAN_STUN_PRIMARY_PORT")]
    pub stun_primary_port: Option<u16>,

    /// Secondary UDP STUN port for NAT type detection (default: 19529)
    #[arg(long, env = "NYAN_STUN_SECONDARY_PORT")]
    pub stun_secondary_port: Option<u16>,

    /// TCP Relay forwarding port (default: 19530)
    #[arg(long, env = "NYAN_RELAY_PORT")]
    pub relay_port: Option<u16>,

    /// HTTP/HTTPS Admin UI & Metrics bind address (default: 127.0.0.1:19531, set to 0 to disable)
    #[arg(long, env = "NYAN_METRICS_BIND")]
    pub metrics_bind: Option<String>,

    /// Optional shared access key required for desktop clients to register
    #[arg(long, env = "NYAN_ACCESS_KEY")]
    pub access_key: Option<String>,

    /// Optional Admin Dashboard bearer token (empty = no login required on local console)
    #[arg(long, env = "NYAN_ADMIN_TOKEN")]
    pub admin_token: Option<String>,

    /// Path to JSON file for persisting Admin/Member accounts
    #[arg(long, env = "NYAN_ACCOUNTS_FILE")]
    pub accounts_file: Option<String>,

    /// Initial Admin account username when bootstrapping (default: admin)
    #[arg(long, env = "NYAN_ADMIN_USERNAME")]
    pub admin_username: Option<String>,

    /// Initial Admin account password (optional; if omitted, first visit to Web Console opens setup wizard)
    #[arg(long, env = "NYAN_ADMIN_PASSWORD")]
    pub admin_password: Option<String>,

    /// Require desktop/mobile clients to sign in with a Member account before registering
    #[arg(long, env = "NYAN_REQUIRE_ACCOUNT_AUTH", default_value_t = false)]
    pub require_account_auth: bool,

    /// Optional PEM certificate file to enable TLS 1.3 on Signaling (19528) and Admin Console (19531)
    #[arg(long, env = "NYAN_TLS_CERT")]
    pub tls_cert: Option<String>,

    /// Optional PEM private key file matching --tls-cert
    #[arg(long, env = "NYAN_TLS_KEY")]
    pub tls_key: Option<String>,

    /// Auto-generate a self-signed TLS 1.3 certificate when no PEM files are provided
    #[arg(long, env = "NYAN_TLS_SELF_SIGNED", default_value_t = false)]
    pub tls_self_signed: bool,

    /// Log level filter (e.g. info, debug)
    #[arg(long, env = "RUST_LOG", default_value = "info")]
    pub log_level: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerConfig {
    pub bind_addr: IpAddr,
    pub signal_port: u16,
    pub stun_primary_port: u16,
    pub stun_secondary_port: u16,
    pub relay_port: u16,
    pub metrics_bind: String,
    pub access_key: String,
    pub admin_token: String,
    pub accounts_file: String,
    pub admin_username: String,
    pub admin_password: String,
    pub require_account_auth: bool,
    pub tls_cert: String,
    pub tls_key: String,
    pub tls_self_signed: bool,
    pub max_relay_sessions: usize,
    pub relay_idle_timeout_secs: u64,
    pub relay_max_mbps_per_session: u32,
    pub peer_ttl_secs: u64,
    pub punch_timeout_ms: u32,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            bind_addr: IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED),
            signal_port: 19528,
            stun_primary_port: 19528,
            stun_secondary_port: 19529,
            relay_port: 19530,
            metrics_bind: "127.0.0.1:19531".to_string(),
            access_key: String::new(),
            admin_token: String::new(),
            accounts_file: String::new(),
            admin_username: "admin".to_string(),
            admin_password: String::new(),
            require_account_auth: false,
            tls_cert: String::new(),
            tls_key: String::new(),
            tls_self_signed: false,
            max_relay_sessions: 256,
            relay_idle_timeout_secs: 120,
            relay_max_mbps_per_session: 0,
            peer_ttl_secs: 45,
            punch_timeout_ms: 2800,
        }
    }
}

impl ServerConfig {
    pub fn load(args: &CliArgs) -> Result<Self> {
        let mut cfg = if let Some(path) = &args.config {
            let content = std::fs::read_to_string(path)
                .with_context(|| format!("Failed to read config file {}", path.display()))?;
            toml::from_str::<ServerConfig>(&content)
                .with_context(|| format!("Failed to parse TOML config {}", path.display()))?
        } else {
            ServerConfig::default()
        };

        if let Some(v) = args.bind_addr {
            cfg.bind_addr = v;
        }
        if let Some(v) = args.signal_port {
            cfg.signal_port = v;
        }
        if let Some(v) = args.stun_primary_port {
            cfg.stun_primary_port = v;
        }
        if let Some(v) = args.stun_secondary_port {
            cfg.stun_secondary_port = v;
        }
        if let Some(v) = args.relay_port {
            cfg.relay_port = v;
        }
        if let Some(v) = &args.metrics_bind {
            cfg.metrics_bind = v.clone();
        }
        if let Some(v) = &args.access_key {
            cfg.access_key = v.clone();
        }
        if let Some(v) = &args.admin_token {
            cfg.admin_token = v.clone();
        }
        if let Some(v) = &args.accounts_file {
            cfg.accounts_file = v.clone();
        }
        if let Some(v) = &args.admin_username {
            cfg.admin_username = v.clone();
        }
        if let Some(v) = &args.admin_password {
            cfg.admin_password = v.clone();
        }
        if args.require_account_auth {
            cfg.require_account_auth = true;
        }
        if let Some(v) = &args.tls_cert {
            cfg.tls_cert = v.clone();
        }
        if let Some(v) = &args.tls_key {
            cfg.tls_key = v.clone();
        }
        if args.tls_self_signed {
            cfg.tls_self_signed = true;
        }

        Ok(cfg)
    }

    pub fn signal_addr(&self) -> SocketAddr {
        SocketAddr::new(self.bind_addr, self.signal_port)
    }

    pub fn stun_primary_addr(&self) -> SocketAddr {
        SocketAddr::new(self.bind_addr, self.stun_primary_port)
    }

    pub fn stun_secondary_addr(&self) -> SocketAddr {
        SocketAddr::new(self.bind_addr, self.stun_secondary_port)
    }

    pub fn relay_addr(&self) -> SocketAddr {
        SocketAddr::new(self.bind_addr, self.relay_port)
    }
}
