use anyhow::{bail, Context, Result};
use clap::Parser;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};

#[derive(Debug, Parser)]
#[command(
    name = "nyan-desk-service",
    version,
    about = "Nyan-Desk Relay, IPv6/IPv4 NAT Hole-Punching, TLS 1.3 & Material 3 Admin Service"
)]
pub struct CliArgs {
    /// Path to TOML config file (defaults to ./config.toml, auto-generated on first run)
    #[arg(short, long, env = "NYAN_CONFIG")]
    pub config: Option<PathBuf>,

    /// Generate a default annotated TOML config file (to --config or ./config.toml) and exit
    #[arg(long, default_value_t = false)]
    pub init_config: bool,

    /// Path to SQLite database file (default: nyan-desk.db next to config.toml; use :memory: for in-memory)
    #[arg(long = "database", alias = "db-path", env = "NYAN_DATABASE_PATH")]
    pub database_path: Option<String>,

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

    /// Tertiary UDP STUN port for 3-probe linear port-stride vs random NAT detection (default: 19532, 0 to disable)
    #[arg(long, env = "NYAN_STUN_TERTIARY_PORT")]
    pub stun_tertiary_port: Option<u16>,

    /// Optional alternate public IP advertised for multi-IP STUN probing
    #[arg(long, env = "NYAN_STUN_ALT_IP")]
    pub stun_alt_ip: Option<String>,

    /// TCP Relay forwarding port (default: 19530)
    #[arg(long, env = "NYAN_RELAY_PORT")]
    pub relay_port: Option<u16>,

    /// HTTP/HTTPS Admin UI & Metrics bind address (default: 127.0.0.1:19531, set to 0 to disable)
    #[arg(long, env = "NYAN_METRICS_BIND")]
    pub metrics_bind: Option<String>,

    /// Optional Admin Dashboard legacy bearer token
    #[arg(long, env = "NYAN_ADMIN_TOKEN")]
    pub admin_token: Option<String>,

    /// Legacy JSON accounts file path (auto-migrated into SQLite if database has no accounts yet)
    #[arg(long, env = "NYAN_ACCOUNTS_FILE")]
    pub accounts_file: Option<String>,

    /// Initial Admin account username when bootstrapping (default: admin)
    #[arg(long, env = "NYAN_ADMIN_USERNAME")]
    pub admin_username: Option<String>,

    /// Initial Admin account password (optional; if omitted, first visit to Web Console opens setup page)
    #[arg(long, env = "NYAN_ADMIN_PASSWORD")]
    pub admin_password: Option<String>,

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
    #[arg(long, env = "RUST_LOG")]
    pub log_level: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerConfig {
    pub bind_addr: IpAddr,
    pub signal_port: u16,
    pub stun_primary_port: u16,
    pub stun_secondary_port: u16,
    pub stun_tertiary_port: u16,
    pub stun_alt_ip: String,
    pub relay_port: u16,
    pub metrics_bind: String,
    pub database_path: String,
    pub admin_token: String,
    pub accounts_file: String,
    pub admin_username: String,
    pub admin_password: String,
    pub tls_cert: String,
    pub tls_key: String,
    pub tls_self_signed: bool,
    pub max_relay_sessions: usize,
    pub relay_idle_timeout_secs: u64,
    pub peer_ttl_secs: u64,
    pub punch_timeout_ms: u32,
    pub log_level: String,
    #[serde(skip)]
    pub config_file_path: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct LoadedConfig {
    pub config: ServerConfig,
    pub created_default_config: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct TomlConfigFile {
    // Structured sections
    server: Option<ServerSection>,
    database: Option<DatabaseSection>,
    auth: Option<AuthSection>,
    tls: Option<TlsSection>,
    relay: Option<RelaySection>,
    logging: Option<LoggingSection>,

    // Legacy flat top-level fields (kept for full backwards compatibility)
    bind_addr: Option<IpAddr>,
    signal_port: Option<u16>,
    stun_primary_port: Option<u16>,
    stun_secondary_port: Option<u16>,
    stun_tertiary_port: Option<u16>,
    stun_alt_ip: Option<String>,
    relay_port: Option<u16>,
    metrics_bind: Option<String>,
    database_path: Option<String>,
    admin_token: Option<String>,
    accounts_file: Option<String>,
    admin_username: Option<String>,
    admin_password: Option<String>,
    tls_cert: Option<String>,
    tls_key: Option<String>,
    tls_self_signed: Option<bool>,
    max_relay_sessions: Option<usize>,
    relay_idle_timeout_secs: Option<u64>,
    peer_ttl_secs: Option<u64>,
    punch_timeout_ms: Option<u32>,
    log_level: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ServerSection {
    bind_addr: Option<IpAddr>,
    signal_port: Option<u16>,
    stun_primary_port: Option<u16>,
    stun_secondary_port: Option<u16>,
    stun_tertiary_port: Option<u16>,
    stun_alt_ip: Option<String>,
    relay_port: Option<u16>,
    metrics_bind: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct DatabaseSection {
    path: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct AuthSection {
    admin_token: Option<String>,
    accounts_file: Option<String>,
    admin_username: Option<String>,
    admin_password: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct TlsSection {
    cert: Option<String>,
    key: Option<String>,
    self_signed: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct RelaySection {
    max_relay_sessions: Option<usize>,
    relay_idle_timeout_secs: Option<u64>,
    peer_ttl_secs: Option<u64>,
    punch_timeout_ms: Option<u32>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct LoggingSection {
    level: Option<String>,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            bind_addr: IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED),
            signal_port: 19528,
            stun_primary_port: 19528,
            stun_secondary_port: 19529,
            stun_tertiary_port: 19532,
            stun_alt_ip: String::new(),
            relay_port: 19530,
            metrics_bind: "127.0.0.1:19531".to_string(),
            database_path: String::new(),
            admin_token: String::new(),
            accounts_file: String::new(),
            admin_username: "admin".to_string(),
            admin_password: String::new(),
            tls_cert: String::new(),
            tls_key: String::new(),
            tls_self_signed: false,
            max_relay_sessions: 256,
            relay_idle_timeout_secs: 120,
            peer_ttl_secs: 45,
            punch_timeout_ms: 2800,
            log_level: "info".to_string(),
            config_file_path: None,
        }
    }
}

impl ServerConfig {
    /// Parse either structured sectioned TOML (`[server]`, `[database]`, `[auth]`, `[tls]`,
    /// `[relay]`, `[logging]`) or legacy flat TOML into `ServerConfig`.
    pub fn from_toml_str(content: &str) -> Result<Self> {
        let parsed: TomlConfigFile =
            toml::from_str(content).context("Failed to parse TOML configuration")?;
        let mut cfg = ServerConfig::default();

        // 1. Legacy flat fields
        if let Some(v) = parsed.bind_addr {
            cfg.bind_addr = v;
        }
        if let Some(v) = parsed.signal_port {
            cfg.signal_port = v;
        }
        if let Some(v) = parsed.stun_primary_port {
            cfg.stun_primary_port = v;
        }
        if let Some(v) = parsed.stun_secondary_port {
            cfg.stun_secondary_port = v;
        }
        if let Some(v) = parsed.stun_tertiary_port {
            cfg.stun_tertiary_port = v;
        }
        if let Some(v) = parsed.stun_alt_ip {
            cfg.stun_alt_ip = v;
        }
        if let Some(v) = parsed.relay_port {
            cfg.relay_port = v;
        }
        if let Some(v) = parsed.metrics_bind {
            cfg.metrics_bind = v;
        }
        if let Some(v) = parsed.database_path {
            cfg.database_path = v;
        }
        if let Some(v) = parsed.admin_token {
            cfg.admin_token = v;
        }
        if let Some(v) = parsed.accounts_file {
            cfg.accounts_file = v;
        }
        if let Some(v) = parsed.admin_username {
            cfg.admin_username = v;
        }
        if let Some(v) = parsed.admin_password {
            cfg.admin_password = v;
        }
        if let Some(v) = parsed.tls_cert {
            cfg.tls_cert = v;
        }
        if let Some(v) = parsed.tls_key {
            cfg.tls_key = v;
        }
        if let Some(v) = parsed.tls_self_signed {
            cfg.tls_self_signed = v;
        }
        if let Some(v) = parsed.max_relay_sessions {
            cfg.max_relay_sessions = v;
        }
        if let Some(v) = parsed.relay_idle_timeout_secs {
            cfg.relay_idle_timeout_secs = v;
        }
        if let Some(v) = parsed.peer_ttl_secs {
            cfg.peer_ttl_secs = v;
        }
        if let Some(v) = parsed.punch_timeout_ms {
            cfg.punch_timeout_ms = v;
        }
        if let Some(v) = parsed.log_level {
            cfg.log_level = v;
        }

        // 2. Structured sections (take precedence over flat aliases if both present)
        if let Some(s) = parsed.server {
            if let Some(v) = s.bind_addr {
                cfg.bind_addr = v;
            }
            if let Some(v) = s.signal_port {
                cfg.signal_port = v;
            }
            if let Some(v) = s.stun_primary_port {
                cfg.stun_primary_port = v;
            }
            if let Some(v) = s.stun_secondary_port {
                cfg.stun_secondary_port = v;
            }
            if let Some(v) = s.stun_tertiary_port {
                cfg.stun_tertiary_port = v;
            }
            if let Some(v) = s.stun_alt_ip {
                cfg.stun_alt_ip = v;
            }
            if let Some(v) = s.relay_port {
                cfg.relay_port = v;
            }
            if let Some(v) = s.metrics_bind {
                cfg.metrics_bind = v;
            }
        }
        if let Some(db) = parsed.database {
            if let Some(v) = db.path {
                cfg.database_path = v;
            }
        }
        if let Some(auth) = parsed.auth {
            if let Some(v) = auth.admin_token {
                cfg.admin_token = v;
            }
            if let Some(v) = auth.accounts_file {
                cfg.accounts_file = v;
            }
            if let Some(v) = auth.admin_username {
                cfg.admin_username = v;
            }
            if let Some(v) = auth.admin_password {
                cfg.admin_password = v;
            }
        }
        if let Some(tls) = parsed.tls {
            if let Some(v) = tls.cert {
                cfg.tls_cert = v;
            }
            if let Some(v) = tls.key {
                cfg.tls_key = v;
            }
            if let Some(v) = tls.self_signed {
                cfg.tls_self_signed = v;
            }
        }
        if let Some(r) = parsed.relay {
            if let Some(v) = r.max_relay_sessions {
                cfg.max_relay_sessions = v;
            }
            if let Some(v) = r.relay_idle_timeout_secs {
                cfg.relay_idle_timeout_secs = v;
            }
            if let Some(v) = r.peer_ttl_secs {
                cfg.peer_ttl_secs = v;
            }
            if let Some(v) = r.punch_timeout_ms {
                cfg.punch_timeout_ms = v;
            }
        }
        if let Some(l) = parsed.logging {
            if let Some(v) = l.level {
                cfg.log_level = v;
            }
        }

        Ok(cfg)
    }

    pub fn from_toml_file(path: &Path) -> Result<Self> {
        let content = std::fs::read_to_string(path)
            .with_context(|| format!("Failed to read config file {}", path.display()))?;
        let mut cfg = Self::from_toml_str(&content)
            .with_context(|| format!("Failed to parse TOML config {}", path.display()))?;
        let canonical = normalize_path_buf(
            std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()),
        );
        let base_dir = canonical.parent();

        // Resolve relative file paths in TOML against the config file directory
        if let Some(dir) = base_dir {
            cfg.database_path = resolve_config_relative_path(&cfg.database_path, dir, true);
            cfg.accounts_file = resolve_config_relative_path(&cfg.accounts_file, dir, false);
            cfg.tls_cert = resolve_config_relative_path(&cfg.tls_cert, dir, false);
            cfg.tls_key = resolve_config_relative_path(&cfg.tls_key, dir, false);
        }
        cfg.config_file_path = Some(canonical);
        Ok(cfg)
    }

    /// Generate a default annotated TOML configuration file at `path`.
    pub fn write_default_toml(path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).with_context(|| {
                    format!("Failed to create config directory {}", parent.display())
                })?;
            }
        }
        std::fs::write(path, DEFAULT_TOML_TEMPLATE)
            .with_context(|| format!("Failed to write default TOML config {}", path.display()))?;
        Ok(())
    }

    /// Pure config loader (loads `--config` if specified, otherwise uses defaults) + CLI overrides.
    pub fn load(args: &CliArgs) -> Result<Self> {
        let mut cfg = if let Some(path) = &args.config {
            Self::from_toml_file(path)?
        } else {
            ServerConfig::default()
        };
        cfg.apply_cli_overrides(args);
        Ok(cfg)
    }

    /// CLI service startup loader:
    /// 1. If `--config` is provided, load it strictly (error if missing).
    /// 2. Otherwise search `./config.toml` and `<exe_dir>/config.toml`.
    /// 3. If neither exists, auto-generate `./config.toml` with annotated defaults and load it.
    /// 4. Apply CLI/ENV overrides and resolve default SQLite path (`nyan-desk.db` next to config).
    pub fn load_with_auto_init(args: &CliArgs) -> Result<LoadedConfig> {
        let mut created_default_config = false;
        let mut cfg = if let Some(path) = &args.config {
            if !path.exists() {
                bail!(
                    "TOML config file not found: {} (use --init-config --config \"{}\" to generate one)",
                    path.display(),
                    path.display()
                );
            }
            Self::from_toml_file(path)?
        } else if let Some(existing) = discover_default_config_path() {
            Self::from_toml_file(&existing)?
        } else {
            let default_path = PathBuf::from("config.toml");
            Self::write_default_toml(&default_path)?;
            created_default_config = true;
            Self::from_toml_file(&default_path)?
        };

        cfg.apply_cli_overrides(args);

        // Default SQLite path when running the standalone binary
        if cfg.database_path.trim().is_empty() {
            let db_path = cfg
                .config_file_path
                .as_deref()
                .and_then(|p| p.parent())
                .filter(|p| !p.as_os_str().is_empty())
                .map(|dir| dir.join("nyan-desk.db"))
                .unwrap_or_else(|| PathBuf::from("nyan-desk.db"));
            cfg.database_path = db_path.to_string_lossy().into_owned();
        }

        // Default legacy JSON accounts path for automatic one-time migration to SQLite
        if cfg.accounts_file.trim().is_empty() {
            let legacy_path = cfg
                .config_file_path
                .as_deref()
                .and_then(|p| p.parent())
                .filter(|p| !p.as_os_str().is_empty())
                .map(|dir| dir.join("nyan-accounts.json"))
                .unwrap_or_else(|| PathBuf::from("nyan-accounts.json"));
            if legacy_path.exists() {
                cfg.accounts_file = legacy_path.to_string_lossy().into_owned();
            }
        }

        Ok(LoadedConfig {
            config: cfg,
            created_default_config,
        })
    }

    fn apply_cli_overrides(&mut self, args: &CliArgs) {
        if let Some(v) = args.bind_addr {
            self.bind_addr = v;
        }
        if let Some(v) = args.signal_port {
            self.signal_port = v;
        }
        if let Some(v) = args.stun_primary_port {
            self.stun_primary_port = v;
        }
        if let Some(v) = args.stun_secondary_port {
            self.stun_secondary_port = v;
        }
        if let Some(v) = args.stun_tertiary_port {
            self.stun_tertiary_port = v;
        }
        if let Some(v) = &args.stun_alt_ip {
            self.stun_alt_ip = v.clone();
        }
        if let Some(v) = args.relay_port {
            self.relay_port = v;
        }
        if let Some(v) = &args.metrics_bind {
            self.metrics_bind = v.clone();
        }
        if let Some(v) = &args.database_path {
            self.database_path = v.clone();
        }
        if let Some(v) = &args.admin_token {
            self.admin_token = v.clone();
        }
        if let Some(v) = &args.accounts_file {
            self.accounts_file = v.clone();
        }
        if let Some(v) = &args.admin_username {
            self.admin_username = v.clone();
        }
        if let Some(v) = &args.admin_password {
            self.admin_password = v.clone();
        }
        if let Some(v) = &args.tls_cert {
            self.tls_cert = v.clone();
        }
        if let Some(v) = &args.tls_key {
            self.tls_key = v.clone();
        }
        if args.tls_self_signed {
            self.tls_self_signed = true;
        }
        if let Some(v) = &args.log_level {
            if !v.trim().is_empty() {
                self.log_level = v.clone();
            }
        }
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

    pub fn stun_tertiary_addr(&self) -> SocketAddr {
        SocketAddr::new(self.bind_addr, self.stun_tertiary_port)
    }

    pub fn relay_addr(&self) -> SocketAddr {
        SocketAddr::new(self.bind_addr, self.relay_port)
    }
}

/// Persists updated runtime tuning parameters back into an existing TOML config file
/// while preserving all comments, formatting, and unrelated sections.
pub fn persist_runtime_values_to_toml(
    path: &Path,
    max_relay_sessions: usize,
    relay_idle_timeout_secs: u64,
    peer_ttl_secs: u64,
    punch_timeout_ms: u32,
) -> Result<()> {
    let original = std::fs::read_to_string(path)
        .with_context(|| format!("Failed to read TOML config {}", path.display()))?;
    let line_ending = if original.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };

    let mut targets: HashMap<&str, String> = HashMap::new();
    targets.insert("max_relay_sessions", max_relay_sessions.to_string());
    targets.insert(
        "relay_idle_timeout_secs",
        relay_idle_timeout_secs.to_string(),
    );
    targets.insert("peer_ttl_secs", peer_ttl_secs.to_string());
    targets.insert("punch_timeout_ms", punch_timeout_ms.to_string());

    let mut updated_keys: HashMap<&str, bool> = HashMap::new();
    let mut in_section: Option<String> = None;
    let mut relay_section_last_line: Option<usize> = None;
    let mut out_lines: Vec<String> = Vec::new();

    for raw_line in original.lines() {
        let trimmed = raw_line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') && !trimmed.starts_with("[[") {
            let sec_name = trimmed[1..trimmed.len() - 1].trim().to_string();
            in_section = Some(sec_name.clone());
            if sec_name == "relay" {
                relay_section_last_line = Some(out_lines.len());
            }
            out_lines.push(raw_line.to_string());
            continue;
        }

        let in_relay_or_root = in_section.is_none() || in_section.as_deref() == Some("relay");
        if in_section.as_deref() == Some("relay") && !trimmed.is_empty() {
            relay_section_last_line = Some(out_lines.len());
        }

        let mut replaced = None;
        if in_relay_or_root && !trimmed.starts_with('#') {
            if let Some(eq_idx) = raw_line.find('=') {
                let key_part = raw_line[..eq_idx].trim();
                if let Some(new_val) = targets.get(key_part) {
                    let rhs = &raw_line[eq_idx + 1..];
                    let inline_comment = rhs.find('#').map(|idx| &rhs[idx..]).unwrap_or("");
                    let leading_ws: String = raw_line
                        .chars()
                        .take_while(|c| c.is_whitespace())
                        .collect();
                    let new_line = if inline_comment.is_empty() {
                        format!("{leading_ws}{key_part} = {new_val}")
                    } else {
                        format!("{leading_ws}{key_part} = {new_val} {inline_comment}")
                    };
                    updated_keys.insert(key_part, true);
                    replaced = Some(new_line);
                }
            }
        }

        out_lines.push(replaced.unwrap_or_else(|| raw_line.to_string()));
    }

    let ordered_keys = [
        "max_relay_sessions",
        "relay_idle_timeout_secs",
        "peer_ttl_secs",
        "punch_timeout_ms",
    ];
    let missing: Vec<String> = ordered_keys
        .iter()
        .filter(|k| !updated_keys.contains_key(**k))
        .map(|k| format!("{k} = {}", targets[*k]))
        .collect();

    if !missing.is_empty() {
        if let Some(idx) = relay_section_last_line {
            let insert_pos = (idx + 1).min(out_lines.len());
            for (offset, line) in missing.into_iter().enumerate() {
                out_lines.insert(insert_pos + offset, line);
            }
        } else {
            if !out_lines.is_empty() && !out_lines.last().unwrap().trim().is_empty() {
                out_lines.push(String::new());
            }
            out_lines.push("[relay]".to_string());
            out_lines.extend(missing);
        }
    }

    let mut rendered = out_lines.join(line_ending);
    if !rendered.ends_with(line_ending) {
        rendered.push_str(line_ending);
    }

    // Validate generated TOML before replacing target file
    ServerConfig::from_toml_str(&rendered)
        .context("Refusing to write invalid TOML after runtime config update")?;

    let tmp_path = path.with_extension("toml.tmp");
    std::fs::write(&tmp_path, rendered.as_bytes())
        .with_context(|| format!("Failed to write temp TOML config {}", tmp_path.display()))?;
    if std::fs::rename(&tmp_path, path).is_err() {
        std::fs::write(path, rendered.as_bytes())
            .with_context(|| format!("Failed to update TOML config {}", path.display()))?;
        let _ = std::fs::remove_file(&tmp_path);
    }
    Ok(())
}

fn discover_default_config_path() -> Option<PathBuf> {
    let cwd_cfg = PathBuf::from("config.toml");
    if cwd_cfg.exists() {
        return Some(cwd_cfg);
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let exe_cfg = dir.join("config.toml");
            if exe_cfg.exists() {
                return Some(exe_cfg);
            }
        }
    }
    None
}

fn resolve_config_relative_path(raw: &str, base_dir: &Path, allow_memory: bool) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if allow_memory && trimmed.eq_ignore_ascii_case(":memory:") {
        return ":memory:".to_string();
    }
    let p = Path::new(trimmed);
    if p.is_absolute() {
        trimmed.to_string()
    } else {
        normalize_path_buf(base_dir.join(p))
            .to_string_lossy()
            .into_owned()
    }
}

fn normalize_path_buf(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        let s = path.to_string_lossy();
        if let Some(stripped) = s.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{stripped}"));
        }
        if let Some(stripped) = s.strip_prefix(r"\\?\") {
            return PathBuf::from(stripped);
        }
    }
    path
}

pub const DEFAULT_TOML_TEMPLATE: &str = r#"# ============================================================================
# Nyan-Desk-Service 配置文件 (TOML)
# 启动时默认自动加载当前目录或可执行文件同目录下的 config.toml；
# 也可通过 `--config <路径>` 或环境变量 `NYAN_CONFIG` 指定其他配置文件。
# 命令行参数与环境变量 (NYAN_*) 的优先级高于本配置文件。
# ============================================================================

[server]
# 监听 IP 地址（默认 0.0.0.0；若需 IPv6/双栈请设为 "::"）
bind_addr = "0.0.0.0"
# 信令 TCP/TLS 端口（设备注册、心跳、账号登录、设备码解析、打洞协调）
signal_port = 19528
# 三端口 UDP STUN / Reflexive 地址与 NAT 端口步长/随机性探测
stun_primary_port = 19528
stun_secondary_port = 19529
stun_tertiary_port = 19532
# 可选：多 IP 服务器可配置第二公网 IP 以进一步提高对称 NAT 区分精度
stun_alt_ip = ""
# 高性能 TCP 中继转发端口（全双工端到端加密流零拷贝透传）
relay_port = 19530
# Material 3 Web 管理后台 & 指标 HTTP/HTTPS 绑定地址（设为 "0" 禁用）
metrics_bind = "127.0.0.1:19531"

[database]
# SQLite 数据库文件路径（持久化账号、登录会话、ACL 封禁名单与审计日志）
# 相对路径相对于本配置文件所在目录解析；设为 ":memory:" 可使用纯内存模式
path = "nyan-desk.db"

[auth]
# 可选：首次启动自动创建的初始管理员用户名与密码
# 若 admin_password 留空，首次打开管理网页将自动进入初始化管理员页面
admin_username = "admin"
admin_password = ""
# 可选：兼容旧版 Web 管理后台传统 Bearer 令牌（留空则完全使用账号密码体系）
admin_token = ""

[tls]
# 可选：为信令端口 (19528) 与管理后台 (19531) 启用 TLS 1.3 加密
# 方式 1：指定 PEM 证书与私钥文件路径
cert = ""
key = ""
# 方式 2：开启后自动签发自签名 SAN 证书并在启动日志输出 SHA-256 指纹
self_signed = false

[relay]
# 最大并发中继会话数（支持在 Web 后台实时热更新并写回本文件）
max_relay_sessions = 256
# 空闲中继会话超时断开（秒）
relay_idle_timeout_secs = 120
# 在线设备心跳超时 TTL（秒）
peer_ttl_secs = 45
# UDP P2P 打洞等待超时（毫秒），超时后自动通知客户端回落至 TCP 中继转发
punch_timeout_ms = 2800

[logging]
# 日志输出级别（trace | debug | info | warn | error）
level = "info"
"#;
