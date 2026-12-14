use crate::accounts::{AccountRole, AccountStore, AccountsSummary};
use crate::config::{persist_runtime_values_to_toml, ServerConfig};
use crate::db::Database;
use crate::protocol::{AccountPeerItem, NatType, ServerSignal};
use anyhow::Result;
use chrono::Utc;
use dashmap::{DashMap, DashSet};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, watch};
use tracing::{debug, warn};

const MAX_HISTORY_POINTS: usize = 60;
const MAX_AUDIT_EVENTS: usize = 200;
const MAX_PERSISTED_AUDIT_EVENTS: usize = 2000;

#[derive(Debug)]
pub struct PeerRecord {
    pub conn_id: u64,
    pub device_id: String,
    pub host_name: String,
    pub host_enabled: bool,
    pub observed_ip: String,
    pub tcp_listen_port: u16,
    pub local_ips: Vec<String>,
    pub udp_local_port: u16,
    pub public_udp_addr: Option<String>,
    pub nat_type: NatType,
    pub nat_port_delta: Option<i16>,
    pub nat_port_random: bool,
    pub upnp_mapped_addr: Option<String>,
    pub public_udp_v6_addr: Option<String>,
    pub public_tcp_addr: Option<String>,
    pub rtt_ms: u32,
    pub supports_nat_plan: bool,
    pub supports_parallel_relay: bool,
    pub supports_birthday_spray: bool,
    pub supports_tcp_punch: bool,
    pub owner_account_id: Option<String>,
    pub owner_username: Option<String>,
    pub owner_display_name: Option<String>,
    pub connected_at_ms: i64,
    pub last_seen: Instant,
    pub signal_tx: mpsc::UnboundedSender<ServerSignal>,
    pub kick_tx: watch::Sender<bool>,
}

pub struct RelayRoom {
    pub session_token: String,
    pub host_device_id: String,
    pub host_name: String,
    pub host_account_id: Option<String>,
    pub host_username: Option<String>,
    pub client_device_id: String,
    pub client_name: String,
    pub client_account_id: Option<String>,
    pub client_username: Option<String>,
    pub same_account: bool,
    pub account_auth_token: Option<String>,
    pub created_at: Instant,
    pub created_at_ms: i64,
    pub relay_notified: bool,
    pub waiting_host: Option<TcpStream>,
    pub waiting_client: Option<TcpStream>,
}

pub struct ActiveRelayRecord {
    pub session_token: String,
    pub host_device_id: String,
    pub host_name: String,
    pub host_account_id: Option<String>,
    pub host_username: Option<String>,
    pub client_device_id: String,
    pub client_name: String,
    pub client_account_id: Option<String>,
    pub client_username: Option<String>,
    pub host_addr: String,
    pub client_addr: String,
    pub started_at: Instant,
    pub started_at_ms: i64,
    pub bytes_h2c: Arc<AtomicU64>,
    pub bytes_c2h: Arc<AtomicU64>,
    pub kill_tx: watch::Sender<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeConfig {
    pub max_relay_sessions: usize,
    pub relay_idle_timeout_secs: u64,
    pub peer_ttl_secs: u64,
    pub punch_timeout_ms: u32,
}

#[derive(Debug, Default)]
pub struct ServiceMetrics {
    pub active_relay_sessions: AtomicUsize,
    pub total_relay_sessions: AtomicU64,
    pub total_punch_attempts: AtomicU64,
    pub total_punch_successes: AtomicU64,
    pub total_relay_fallbacks: AtomicU64,
    pub total_relayed_bytes: AtomicU64,
    pub total_stun_probes: AtomicU64,
    pub total_rejected_auths: AtomicU64,
}

#[derive(Debug, Clone, Serialize)]
pub struct MetricsSnapshot {
    pub uptime_secs: u64,
    pub online_peers: usize,
    pub pending_rooms: usize,
    pub active_relay_sessions: usize,
    pub total_relay_sessions: u64,
    pub total_punch_attempts: u64,
    pub total_punch_successes: u64,
    pub total_relay_fallbacks: u64,
    pub total_relayed_bytes: u64,
    pub total_stun_probes: u64,
    pub total_rejected_auths: u64,
    pub current_bps: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct TimeSeriesPoint {
    pub timestamp_ms: i64,
    pub bytes_per_sec: u64,
    pub online_peers: usize,
    pub active_relays: usize,
    pub stun_per_sec: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct AuditEvent {
    pub id: u64,
    pub timestamp_ms: i64,
    pub level: String,    // "info" | "success" | "warn" | "error"
    pub category: String, // "peer" | "punch" | "relay" | "security" | "config"
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct PeerSummary {
    pub device_id: String,
    pub host_name: String,
    pub host_enabled: bool,
    pub observed_ip: String,
    pub tcp_listen_port: u16,
    pub local_ips: Vec<String>,
    pub udp_local_port: u16,
    pub public_udp_addr: Option<String>,
    pub nat_type: NatType,
    pub owner_account_id: Option<String>,
    pub owner_username: Option<String>,
    pub owner_display_name: Option<String>,
    pub connected_at_ms: i64,
    pub last_seen_ago_secs: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ActiveRelaySummary {
    pub session_token: String,
    pub host_device_id: String,
    pub host_name: String,
    pub host_account_id: Option<String>,
    pub host_username: Option<String>,
    pub client_device_id: String,
    pub client_name: String,
    pub client_account_id: Option<String>,
    pub client_username: Option<String>,
    pub host_addr: String,
    pub client_addr: String,
    pub started_at_ms: i64,
    pub duration_secs: u64,
    pub bytes_h2c: u64,
    pub bytes_c2h: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct PendingRoomSummary {
    pub session_token: String,
    pub host_device_id: String,
    pub host_name: String,
    pub host_account_id: Option<String>,
    pub host_username: Option<String>,
    pub client_device_id: String,
    pub client_name: String,
    pub client_account_id: Option<String>,
    pub client_username: Option<String>,
    pub created_at_ms: i64,
    pub age_secs: u64,
    pub relay_notified: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ServerEndpointsInfo {
    pub version: String,
    pub bind_addr: String,
    pub signal_port: u16,
    pub stun_primary_port: u16,
    pub stun_secondary_port: u16,
    pub relay_port: u16,
    pub max_relay_sessions: usize,
    pub accounts_initialized: bool,
    pub admin_auth_enabled: bool,
    pub tls_enabled: bool,
    pub tls_cert_fingerprint: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub config_file_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub database_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub database_engine: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct NatBreakdown {
    pub open_or_cone: usize,
    pub symmetric: usize,
    pub unknown: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct AdminOverviewPayload {
    pub viewer_role: AccountRole,
    pub stats: MetricsSnapshot,
    pub server: ServerEndpointsInfo,
    pub accounts_summary: Option<AccountsSummary>,
    pub nat_breakdown: NatBreakdown,
    pub history: Vec<TimeSeriesPoint>,
    pub peers: Vec<PeerSummary>,
    pub active_relays: Vec<ActiveRelaySummary>,
    pub pending_rooms: Vec<PendingRoomSummary>,
    pub recent_events: Vec<AuditEvent>,
    pub blocked_devices: Vec<String>,
    pub blocked_ips: Vec<String>,
}

pub struct AppState {
    pub config: ServerConfig,
    pub db: Arc<Database>,
    pub runtime: RwLock<RuntimeConfig>,
    pub accounts: AccountStore,
    pub started_at: Instant,
    pub next_conn_id: AtomicU64,
    pub next_event_id: AtomicU64,
    audit_write_count: AtomicU64,
    pub peers: DashMap<String, PeerRecord>,
    pub relay_rooms: DashMap<String, RelayRoom>,
    pub active_relays: DashMap<String, ActiveRelayRecord>,
    pub blocked_devices: DashSet<String>,
    pub blocked_ips: DashSet<String>,
    pub metrics: ServiceMetrics,
    pub actual_signal_port: AtomicU64,
    pub actual_relay_port: AtomicU64,
    pub actual_stun_primary_port: AtomicU64,
    pub actual_stun_secondary_port: AtomicU64,
    pub actual_stun_tertiary_port: AtomicU64,
    pub tls_fingerprint: RwLock<String>,
    history: RwLock<VecDeque<TimeSeriesPoint>>,
    events: RwLock<VecDeque<AuditEvent>>,
    last_sample_bytes: AtomicU64,
    last_sample_stun: AtomicU64,
    current_bps: AtomicU64,
}

impl AppState {
    pub fn new(config: ServerConfig) -> Result<Arc<Self>> {
        let db_path = if config.database_path.trim().is_empty() {
            None
        } else {
            Some(PathBuf::from(config.database_path.trim()))
        };
        let db = Arc::new(Database::open(db_path.as_deref())?);

        let legacy_accounts_path = if config.accounts_file.trim().is_empty() {
            None
        } else {
            Some(PathBuf::from(config.accounts_file.trim()))
        };
        let accounts = AccountStore::load_or_init(
            Arc::clone(&db),
            legacy_accounts_path,
            &config.admin_username,
            &config.admin_password,
        )?;

        let (persisted_blocked_devices, persisted_blocked_ips) = db.load_acl_blocks()?;
        let blocked_devices = DashSet::new();
        for d in persisted_blocked_devices {
            blocked_devices.insert(d);
        }
        let blocked_ips = DashSet::new();
        for ip in persisted_blocked_ips {
            blocked_ips.insert(ip);
        }

        let persisted_events = db.load_recent_audit_events(MAX_AUDIT_EVENTS)?;
        let max_event_id = persisted_events.iter().map(|e| e.id).max().unwrap_or(0);
        let mut initial_events = VecDeque::with_capacity(MAX_AUDIT_EVENTS);
        for ev in persisted_events {
            initial_events.push_back(ev);
        }

        let signal_port = config.signal_port as u64;
        let relay_port = config.relay_port as u64;
        let stun_p = config.stun_primary_port as u64;
        let stun_s = config.stun_secondary_port as u64;
        let stun_t = config.stun_tertiary_port as u64;
        let runtime = RuntimeConfig {
            max_relay_sessions: config.max_relay_sessions,
            relay_idle_timeout_secs: config.relay_idle_timeout_secs,
            peer_ttl_secs: config.peer_ttl_secs,
            punch_timeout_ms: config.punch_timeout_ms,
        };
        let db_engine = db.engine_label();
        let state = Arc::new(Self {
            config,
            db,
            runtime: RwLock::new(runtime),
            accounts,
            started_at: Instant::now(),
            next_conn_id: AtomicU64::new(1),
            next_event_id: AtomicU64::new(max_event_id.saturating_add(1)),
            audit_write_count: AtomicU64::new(0),
            peers: DashMap::new(),
            relay_rooms: DashMap::new(),
            active_relays: DashMap::new(),
            blocked_devices,
            blocked_ips,
            metrics: ServiceMetrics::default(),
            actual_signal_port: AtomicU64::new(signal_port),
            actual_relay_port: AtomicU64::new(relay_port),
            actual_stun_primary_port: AtomicU64::new(stun_p),
            actual_stun_secondary_port: AtomicU64::new(stun_s),
            actual_stun_tertiary_port: AtomicU64::new(stun_t),
            tls_fingerprint: RwLock::new(String::new()),
            history: RwLock::new(VecDeque::with_capacity(MAX_HISTORY_POINTS)),
            events: RwLock::new(initial_events),
            last_sample_bytes: AtomicU64::new(0),
            last_sample_stun: AtomicU64::new(0),
            current_bps: AtomicU64::new(0),
        });
        state.push_event(
            "info",
            "config",
            format!("Nyan-Desk-Service 后台引擎已启动（{db_engine}）"),
        );
        Ok(state)
    }

    pub fn runtime_config(&self) -> RuntimeConfig {
        self.runtime.read().unwrap().clone()
    }

    /// Hot-reloads runtime parameters in memory and persists them back to `config.toml`
    /// if a TOML config file is attached. Returns `true` if persisted to TOML.
    pub fn update_runtime_config(&self, updated: RuntimeConfig) -> bool {
        {
            let mut guard = self.runtime.write().unwrap();
            *guard = updated.clone();
        }
        let persisted = if let Some(ref path) = self.config.config_file_path {
            if path.exists() {
                match persist_runtime_values_to_toml(
                    path,
                    updated.max_relay_sessions,
                    updated.relay_idle_timeout_secs,
                    updated.peer_ttl_secs,
                    updated.punch_timeout_ms,
                ) {
                    Ok(()) => true,
                    Err(err) => {
                        warn!(path = %path.display(), error = %err, "Failed to persist runtime config to TOML");
                        false
                    }
                }
            } else {
                false
            }
        } else {
            false
        };
        if persisted {
            self.push_event("success", "config", "运行期服务端参数已热更新并同步保存至 TOML 配置文件");
        } else {
            self.push_event("success", "config", "运行期服务端参数已热更新");
        }
        persisted
    }

    pub fn block_device(&self, norm_device_id: &str) {
        self.blocked_devices.insert(norm_device_id.to_string());
        if let Err(err) =
            self.db
                .insert_acl_block("device", norm_device_id, Utc::now().timestamp_millis())
        {
            warn!(error = %err, "Failed to persist blocked device to SQLite");
        }
    }

    pub fn block_ip(&self, ip: &str) {
        self.blocked_ips.insert(ip.to_string());
        if let Err(err) = self
            .db
            .insert_acl_block("ip", ip, Utc::now().timestamp_millis())
        {
            warn!(error = %err, "Failed to persist blocked IP to SQLite");
        }
    }

    pub fn unblock_device(&self, device_id: &str) -> bool {
        let removed = self.blocked_devices.remove(device_id).is_some();
        if removed {
            if let Err(err) = self.db.delete_acl_block("device", device_id) {
                warn!(error = %err, "Failed to remove blocked device from SQLite");
            }
        }
        removed
    }

    pub fn unblock_ip(&self, ip: &str) -> bool {
        let removed = self.blocked_ips.remove(ip).is_some();
        if removed {
            if let Err(err) = self.db.delete_acl_block("ip", ip) {
                warn!(error = %err, "Failed to remove blocked IP from SQLite");
            }
        }
        removed
    }

    pub fn signal_port(&self) -> u16 {
        self.actual_signal_port.load(Ordering::Relaxed) as u16
    }

    pub fn relay_port(&self) -> u16 {
        self.actual_relay_port.load(Ordering::Relaxed) as u16
    }

    pub fn stun_primary_port(&self) -> u16 {
        self.actual_stun_primary_port.load(Ordering::Relaxed) as u16
    }

    pub fn stun_secondary_port(&self) -> u16 {
        self.actual_stun_secondary_port.load(Ordering::Relaxed) as u16
    }

    pub fn stun_tertiary_port(&self) -> u16 {
        self.actual_stun_tertiary_port.load(Ordering::Relaxed) as u16
    }

    pub fn stun_alt_ip(&self) -> Option<String> {
        let s = self.config.stun_alt_ip.trim();
        if s.is_empty() {
            None
        } else {
            Some(s.to_string())
        }
    }

    pub fn next_connection_id(&self) -> u64 {
        self.next_conn_id.fetch_add(1, Ordering::Relaxed)
    }

    pub fn generate_session_token() -> String {
        let mut bytes = [0u8; 16];
        rand::fill(&mut bytes);
        hex::encode(bytes)
    }

    pub fn generate_account_auth_token() -> String {
        let mut bytes = [0u8; 32];
        rand::fill(&mut bytes);
        hex::encode(bytes)
    }

    pub fn list_account_peer_items(
        &self,
        account_id: &str,
        exclude_device_id: Option<&str>,
    ) -> Vec<AccountPeerItem> {
        let mut out: Vec<AccountPeerItem> = self
            .peers
            .iter()
            .filter(|e| {
                let p = e.value();
                p.owner_account_id.as_deref() == Some(account_id)
                    && exclude_device_id.map(|ex| p.device_id != ex).unwrap_or(true)
            })
            .map(|e| {
                let p = e.value();
                AccountPeerItem {
                    device_id: p.device_id.clone(),
                    host_name: p.host_name.clone(),
                    host_enabled: p.host_enabled,
                    nat_type: p.nat_type,
                    observed_ip: p.observed_ip.clone(),
                    tcp_listen_port: p.tcp_listen_port,
                    connected_at_ms: p.connected_at_ms,
                }
            })
            .collect();
        out.sort_by(|a, b| {
            b.host_enabled
                .cmp(&a.host_enabled)
                .then_with(|| b.connected_at_ms.cmp(&a.connected_at_ms))
                .then_with(|| a.device_id.cmp(&b.device_id))
        });
        out
    }

    pub fn broadcast_account_peers(&self, account_id: &str, exclude_recipient: Option<&str>) {
        let all_items = self.list_account_peer_items(account_id, None);
        let recipients: Vec<(String, mpsc::UnboundedSender<ServerSignal>)> = self
            .peers
            .iter()
            .filter(|e| {
                let p = e.value();
                p.owner_account_id.as_deref() == Some(account_id)
                    && exclude_recipient.map(|ex| p.device_id != ex).unwrap_or(true)
            })
            .map(|e| (e.value().device_id.clone(), e.value().signal_tx.clone()))
            .collect();

        for (dev_id, tx) in recipients {
            let peers: Vec<AccountPeerItem> = all_items
                .iter()
                .filter(|item| item.device_id != dev_id)
                .cloned()
                .collect();
            let _ = tx.send(ServerSignal::AccountPeersUpdated { peers });
        }
    }

    pub fn is_blocked(&self, device_id: &str, ip: &str) -> bool {
        self.blocked_devices.contains(device_id) || self.blocked_ips.contains(ip)
    }

    pub fn kick_peer(&self, device_id: &str) -> bool {
        self.kick_peer_with_actor(device_id, "管理员")
    }

    pub fn kick_peer_with_actor(&self, device_id: &str, actor: &str) -> bool {
        if let Some((_, rec)) = self.peers.remove(device_id) {
            let owner_account_id = rec.owner_account_id.clone();
            let _ = rec.kick_tx.send(true);
            self.push_event(
                "warn",
                "security",
                format!("{}强制踢出在线设备 {} ({})", actor, device_id, rec.host_name),
            );
            if let Some(aid) = owner_account_id {
                self.broadcast_account_peers(&aid, None);
            }
            true
        } else {
            false
        }
    }

    pub fn kick_account_sessions(&self, account_id: &str, reason: &str) -> usize {
        let peer_ids: Vec<String> = self
            .peers
            .iter()
            .filter(|e| e.value().owner_account_id.as_deref() == Some(account_id))
            .map(|e| e.key().clone())
            .collect();
        let mut kicked = 0usize;
        for id in peer_ids {
            if let Some((_, rec)) = self.peers.remove(&id) {
                let _ = rec.kick_tx.send(true);
                kicked += 1;
            }
        }
        let relay_tokens: Vec<String> = self
            .active_relays
            .iter()
            .filter(|e| {
                e.value().host_account_id.as_deref() == Some(account_id)
                    || e.value().client_account_id.as_deref() == Some(account_id)
            })
            .map(|e| e.key().clone())
            .collect();
        for tok in relay_tokens {
            if let Some(entry) = self.active_relays.get(&tok) {
                let _ = entry.kill_tx.send(true);
            }
        }
        if kicked > 0 {
            self.push_event(
                "warn",
                "account",
                format!("已因「{}」强制下线 {} 台关联客户端设备", reason, kicked),
            );
        }
        kicked
    }

    pub fn count_online_devices_for_account(&self, account_id: &str) -> usize {
        self.peers
            .iter()
            .filter(|e| e.value().owner_account_id.as_deref() == Some(account_id))
            .count()
    }

    pub fn kick_relay(&self, session_token: &str) -> bool {
        self.kick_relay_with_actor(session_token, "管理员")
    }

    pub fn kick_relay_with_actor(&self, session_token: &str, actor: &str) -> bool {
        if let Some(entry) = self.active_relays.get(session_token) {
            let _ = entry.kill_tx.send(true);
            self.push_event(
                "warn",
                "relay",
                format!(
                    "{}断开活跃中继会话 {} ({} ↔ {})",
                    actor,
                    &session_token[..session_token.len().min(8)],
                    entry.client_name,
                    entry.host_name
                ),
            );
            true
        } else {
            false
        }
    }

    pub fn push_event(&self, level: &str, category: &str, message: impl Into<String>) {
        let msg = message.into();
        let now_ms = Utc::now().timestamp_millis();
        let ev = match self.db.insert_audit_event(now_ms, level, category, &msg) {
            Ok(persisted) => {
                let writes = self.audit_write_count.fetch_add(1, Ordering::Relaxed) + 1;
                if writes.is_multiple_of(100) {
                    let _ = self.db.prune_audit_events(MAX_PERSISTED_AUDIT_EVENTS);
                }
                persisted
            }
            Err(err) => {
                warn!(error = %err, "Failed to persist audit event to SQLite");
                AuditEvent {
                    id: self.next_event_id.fetch_add(1, Ordering::Relaxed),
                    timestamp_ms: now_ms,
                    level: level.to_string(),
                    category: category.to_string(),
                    message: msg,
                }
            }
        };
        if let Ok(mut guard) = self.events.write() {
            guard.push_front(ev);
            while guard.len() > MAX_AUDIT_EVENTS {
                guard.pop_back();
            }
        }
    }

    pub fn record_telemetry_sample(&self, interval_secs: u64) {
        let interval = interval_secs.max(1);
        let cur_bytes = self.metrics.total_relayed_bytes.load(Ordering::Relaxed);
        let prev_bytes = self.last_sample_bytes.swap(cur_bytes, Ordering::Relaxed);
        let bps = cur_bytes.saturating_sub(prev_bytes) / interval;
        self.current_bps.store(bps, Ordering::Relaxed);

        let cur_stun = self.metrics.total_stun_probes.load(Ordering::Relaxed);
        let prev_stun = self.last_sample_stun.swap(cur_stun, Ordering::Relaxed);
        let stun_ps = cur_stun.saturating_sub(prev_stun) / interval;

        let pt = TimeSeriesPoint {
            timestamp_ms: Utc::now().timestamp_millis(),
            bytes_per_sec: bps,
            online_peers: self.peers.len(),
            active_relays: self.active_relays.len(),
            stun_per_sec: stun_ps,
        };
        if let Ok(mut guard) = self.history.write() {
            guard.push_back(pt);
            while guard.len() > MAX_HISTORY_POINTS {
                guard.pop_front();
            }
        }
    }

    pub fn snapshot(&self) -> MetricsSnapshot {
        MetricsSnapshot {
            uptime_secs: self.started_at.elapsed().as_secs(),
            online_peers: self.peers.len(),
            pending_rooms: self.relay_rooms.len(),
            active_relay_sessions: self.metrics.active_relay_sessions.load(Ordering::Relaxed),
            total_relay_sessions: self.metrics.total_relay_sessions.load(Ordering::Relaxed),
            total_punch_attempts: self.metrics.total_punch_attempts.load(Ordering::Relaxed),
            total_punch_successes: self.metrics.total_punch_successes.load(Ordering::Relaxed),
            total_relay_fallbacks: self.metrics.total_relay_fallbacks.load(Ordering::Relaxed),
            total_relayed_bytes: self.metrics.total_relayed_bytes.load(Ordering::Relaxed),
            total_stun_probes: self.metrics.total_stun_probes.load(Ordering::Relaxed),
            total_rejected_auths: self.metrics.total_rejected_auths.load(Ordering::Relaxed),
            current_bps: self.current_bps.load(Ordering::Relaxed),
        }
    }

    pub fn list_peers(&self) -> Vec<PeerSummary> {
        self.list_peers_for_account(None)
    }

    pub fn list_peers_for_account(&self, account_id: Option<&str>) -> Vec<PeerSummary> {
        let now = Instant::now();
        let mut out: Vec<PeerSummary> = self
            .peers
            .iter()
            .filter(|e| {
                account_id
                    .map(|aid| e.value().owner_account_id.as_deref() == Some(aid))
                    .unwrap_or(true)
            })
            .map(|e| {
                let p = e.value();
                PeerSummary {
                    device_id: p.device_id.clone(),
                    host_name: p.host_name.clone(),
                    host_enabled: p.host_enabled,
                    observed_ip: p.observed_ip.clone(),
                    tcp_listen_port: p.tcp_listen_port,
                    local_ips: p.local_ips.clone(),
                    udp_local_port: p.udp_local_port,
                    public_udp_addr: p.public_udp_addr.clone(),
                    nat_type: p.nat_type,
                    owner_account_id: p.owner_account_id.clone(),
                    owner_username: p.owner_username.clone(),
                    owner_display_name: p.owner_display_name.clone(),
                    connected_at_ms: p.connected_at_ms,
                    last_seen_ago_secs: now.duration_since(p.last_seen).as_secs(),
                }
            })
            .collect();
        out.sort_by_key(|a| std::cmp::Reverse(a.connected_at_ms));
        out
    }

    pub fn list_active_relays(&self) -> Vec<ActiveRelaySummary> {
        self.list_active_relays_for_account(None)
    }

    pub fn list_active_relays_for_account(
        &self,
        account_id: Option<&str>,
    ) -> Vec<ActiveRelaySummary> {
        let now = Instant::now();
        let mut out: Vec<ActiveRelaySummary> = self
            .active_relays
            .iter()
            .filter(|e| {
                account_id
                    .map(|aid| {
                        e.value().host_account_id.as_deref() == Some(aid)
                            || e.value().client_account_id.as_deref() == Some(aid)
                    })
                    .unwrap_or(true)
            })
            .map(|e| {
                let r = e.value();
                ActiveRelaySummary {
                    session_token: r.session_token.clone(),
                    host_device_id: r.host_device_id.clone(),
                    host_name: r.host_name.clone(),
                    host_account_id: r.host_account_id.clone(),
                    host_username: r.host_username.clone(),
                    client_device_id: r.client_device_id.clone(),
                    client_name: r.client_name.clone(),
                    client_account_id: r.client_account_id.clone(),
                    client_username: r.client_username.clone(),
                    host_addr: r.host_addr.clone(),
                    client_addr: r.client_addr.clone(),
                    started_at_ms: r.started_at_ms,
                    duration_secs: now.duration_since(r.started_at).as_secs(),
                    bytes_h2c: r.bytes_h2c.load(Ordering::Relaxed),
                    bytes_c2h: r.bytes_c2h.load(Ordering::Relaxed),
                }
            })
            .collect();
        out.sort_by_key(|a| std::cmp::Reverse(a.started_at_ms));
        out
    }

    pub fn list_pending_rooms(&self) -> Vec<PendingRoomSummary> {
        self.list_pending_rooms_for_account(None)
    }

    pub fn list_pending_rooms_for_account(
        &self,
        account_id: Option<&str>,
    ) -> Vec<PendingRoomSummary> {
        let now = Instant::now();
        self.relay_rooms
            .iter()
            .filter(|e| {
                account_id
                    .map(|aid| {
                        e.value().host_account_id.as_deref() == Some(aid)
                            || e.value().client_account_id.as_deref() == Some(aid)
                    })
                    .unwrap_or(true)
            })
            .map(|e| {
                let r = e.value();
                PendingRoomSummary {
                    session_token: r.session_token.clone(),
                    host_device_id: r.host_device_id.clone(),
                    host_name: r.host_name.clone(),
                    host_account_id: r.host_account_id.clone(),
                    host_username: r.host_username.clone(),
                    client_device_id: r.client_device_id.clone(),
                    client_name: r.client_name.clone(),
                    client_account_id: r.client_account_id.clone(),
                    client_username: r.client_username.clone(),
                    created_at_ms: r.created_at_ms,
                    age_secs: now.duration_since(r.created_at).as_secs(),
                    relay_notified: r.relay_notified,
                }
            })
            .collect()
    }

    pub fn recent_events(&self) -> Vec<AuditEvent> {
        self.events
            .read()
            .map(|g| g.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub fn history_points(&self) -> Vec<TimeSeriesPoint> {
        self.history
            .read()
            .map(|g| g.iter().cloned().collect())
            .unwrap_or_default()
    }

    fn server_endpoints_info(&self, include_storage_meta: bool) -> ServerEndpointsInfo {
        let rt = self.runtime_config();
        ServerEndpointsInfo {
            version: env!("CARGO_PKG_VERSION").to_string(),
            bind_addr: self.config.bind_addr.to_string(),
            signal_port: self.signal_port(),
            stun_primary_port: self.stun_primary_port(),
            stun_secondary_port: self.stun_secondary_port(),
            relay_port: self.relay_port(),
            max_relay_sessions: rt.max_relay_sessions,
            accounts_initialized: self.accounts.has_admin(),
            admin_auth_enabled: !self.config.admin_token.is_empty() || self.accounts.has_admin(),
            tls_enabled: !self.tls_fingerprint.read().unwrap().is_empty(),
            tls_cert_fingerprint: self.tls_fingerprint.read().unwrap().clone(),
            config_file_path: if include_storage_meta {
                self.config
                    .config_file_path
                    .as_ref()
                    .map(|p| p.to_string_lossy().into_owned())
            } else {
                None
            },
            database_path: if include_storage_meta {
                Some(self.db.display_path())
            } else {
                None
            },
            database_engine: if include_storage_meta {
                Some(self.db.engine_label())
            } else {
                None
            },
        }
    }

    fn compute_nat_breakdown(peers: &[PeerSummary]) -> NatBreakdown {
        let mut nat = NatBreakdown {
            open_or_cone: 0,
            symmetric: 0,
            unknown: 0,
        };
        for p in peers {
            match p.nat_type {
                NatType::OpenOrCone => nat.open_or_cone += 1,
                NatType::Symmetric => nat.symmetric += 1,
                NatType::Unknown => nat.unknown += 1,
            }
        }
        nat
    }

    pub fn admin_overview(&self) -> AdminOverviewPayload {
        let peers = self.list_peers();
        let nat = Self::compute_nat_breakdown(&peers);
        let mut blocked_devices: Vec<String> =
            self.blocked_devices.iter().map(|s| s.clone()).collect();
        blocked_devices.sort();
        let mut blocked_ips: Vec<String> = self.blocked_ips.iter().map(|s| s.clone()).collect();
        blocked_ips.sort();

        AdminOverviewPayload {
            viewer_role: AccountRole::Admin,
            stats: self.snapshot(),
            server: self.server_endpoints_info(true),
            accounts_summary: Some(self.accounts.summary()),
            nat_breakdown: nat,
            history: self.history_points(),
            peers,
            active_relays: self.list_active_relays(),
            pending_rooms: self.list_pending_rooms(),
            recent_events: self.recent_events(),
            blocked_devices,
            blocked_ips,
        }
    }

    pub fn member_overview(&self, account_id: &str) -> AdminOverviewPayload {
        let peers = self.list_peers_for_account(Some(account_id));
        let active_relays = self.list_active_relays_for_account(Some(account_id));
        let pending_rooms = self.list_pending_rooms_for_account(Some(account_id));
        let nat = Self::compute_nat_breakdown(&peers);
        let member_relayed_bytes: u64 = active_relays
            .iter()
            .map(|r| r.bytes_h2c.saturating_add(r.bytes_c2h))
            .sum();

        AdminOverviewPayload {
            viewer_role: AccountRole::Member,
            stats: MetricsSnapshot {
                uptime_secs: self.started_at.elapsed().as_secs(),
                online_peers: peers.len(),
                pending_rooms: pending_rooms.len(),
                active_relay_sessions: active_relays.len(),
                total_relay_sessions: active_relays.len() as u64,
                total_punch_attempts: 0,
                total_punch_successes: 0,
                total_relay_fallbacks: 0,
                total_relayed_bytes: member_relayed_bytes,
                total_stun_probes: 0,
                total_rejected_auths: 0,
                current_bps: 0,
            },
            server: self.server_endpoints_info(false),
            accounts_summary: None,
            nat_breakdown: nat,
            history: Vec::new(),
            peers,
            active_relays,
            pending_rooms,
            recent_events: Vec::new(),
            blocked_devices: Vec::new(),
            blocked_ips: Vec::new(),
        }
    }

    pub fn cleanup_expired(&self) {
        let now = Instant::now();
        let rt = self.runtime_config();
        let peer_ttl = Duration::from_secs(rt.peer_ttl_secs.max(15));
        let room_ttl = Duration::from_secs(60);

        let expired_peers: Vec<String> = self
            .peers
            .iter()
            .filter(|entry| now.duration_since(entry.last_seen) > peer_ttl)
            .map(|entry| entry.key().clone())
            .collect();
        let mut affected_accounts = std::collections::HashSet::new();
        for id in expired_peers {
            debug!(device_id = %id, "Removing expired peer due to heartbeat timeout");
            if let Some((_, rec)) = self.peers.remove(&id) {
                if let Some(aid) = rec.owner_account_id {
                    affected_accounts.insert(aid);
                }
                let _ = rec.kick_tx.send(true);
                self.push_event("warn", "peer", format!("设备 {} 心跳超时已离线", id));
            }
        }
        for aid in affected_accounts {
            self.broadcast_account_peers(&aid, None);
        }

        let expired_rooms: Vec<String> = self
            .relay_rooms
            .iter()
            .filter(|entry| now.duration_since(entry.created_at) > room_ttl)
            .map(|entry| entry.key().clone())
            .collect();
        for token in expired_rooms {
            debug!(session_token = %token, "Removing expired unused relay room");
            self.relay_rooms.remove(&token);
        }

        self.accounts.cleanup_expired_sessions();
    }
}
