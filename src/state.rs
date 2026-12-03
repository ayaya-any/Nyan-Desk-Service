use crate::config::ServerConfig;
use crate::protocol::{NatType, ServerSignal};
use chrono::Utc;
use dashmap::{DashMap, DashSet};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, watch};
use tracing::debug;

const MAX_HISTORY_POINTS: usize = 60;
const MAX_AUDIT_EVENTS: usize = 200;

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
    pub connected_at_ms: i64,
    pub last_seen: Instant,
    pub signal_tx: mpsc::UnboundedSender<ServerSignal>,
    pub kick_tx: watch::Sender<bool>,
}

pub struct RelayRoom {
    pub session_token: String,
    pub host_device_id: String,
    pub host_name: String,
    pub client_device_id: String,
    pub client_name: String,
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
    pub client_device_id: String,
    pub client_name: String,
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
    pub access_key: String,
    pub max_relay_sessions: usize,
    pub relay_idle_timeout_secs: u64,
    pub relay_max_mbps_per_session: u32,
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
    pub connected_at_ms: i64,
    pub last_seen_ago_secs: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ActiveRelaySummary {
    pub session_token: String,
    pub host_device_id: String,
    pub host_name: String,
    pub client_device_id: String,
    pub client_name: String,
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
    pub client_device_id: String,
    pub client_name: String,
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
    pub relay_max_mbps_per_session: u32,
    pub access_key_enabled: bool,
    pub admin_auth_enabled: bool,
    pub tls_enabled: bool,
    pub tls_cert_fingerprint: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct NatBreakdown {
    pub open_or_cone: usize,
    pub symmetric: usize,
    pub unknown: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct AdminOverviewPayload {
    pub stats: MetricsSnapshot,
    pub server: ServerEndpointsInfo,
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
    pub runtime: RwLock<RuntimeConfig>,
    pub started_at: Instant,
    pub next_conn_id: AtomicU64,
    pub next_event_id: AtomicU64,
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
    pub tls_fingerprint: RwLock<String>,
    history: RwLock<VecDeque<TimeSeriesPoint>>,
    events: RwLock<VecDeque<AuditEvent>>,
    last_sample_bytes: AtomicU64,
    last_sample_stun: AtomicU64,
    current_bps: AtomicU64,
}

impl AppState {
    pub fn new(config: ServerConfig) -> Arc<Self> {
        let signal_port = config.signal_port as u64;
        let relay_port = config.relay_port as u64;
        let stun_p = config.stun_primary_port as u64;
        let stun_s = config.stun_secondary_port as u64;
        let runtime = RuntimeConfig {
            access_key: config.access_key.clone(),
            max_relay_sessions: config.max_relay_sessions,
            relay_idle_timeout_secs: config.relay_idle_timeout_secs,
            relay_max_mbps_per_session: config.relay_max_mbps_per_session,
            peer_ttl_secs: config.peer_ttl_secs,
            punch_timeout_ms: config.punch_timeout_ms,
        };
        let state = Arc::new(Self {
            config,
            runtime: RwLock::new(runtime),
            started_at: Instant::now(),
            next_conn_id: AtomicU64::new(1),
            next_event_id: AtomicU64::new(1),
            peers: DashMap::new(),
            relay_rooms: DashMap::new(),
            active_relays: DashMap::new(),
            blocked_devices: DashSet::new(),
            blocked_ips: DashSet::new(),
            metrics: ServiceMetrics::default(),
            actual_signal_port: AtomicU64::new(signal_port),
            actual_relay_port: AtomicU64::new(relay_port),
            actual_stun_primary_port: AtomicU64::new(stun_p),
            actual_stun_secondary_port: AtomicU64::new(stun_s),
            tls_fingerprint: RwLock::new(String::new()),
            history: RwLock::new(VecDeque::with_capacity(MAX_HISTORY_POINTS)),
            events: RwLock::new(VecDeque::with_capacity(MAX_AUDIT_EVENTS)),
            last_sample_bytes: AtomicU64::new(0),
            last_sample_stun: AtomicU64::new(0),
            current_bps: AtomicU64::new(0),
        });
        state.push_event("info", "config", "Nyan-Desk-Service 后台引擎已启动");
        state
    }

    pub fn runtime_config(&self) -> RuntimeConfig {
        self.runtime.read().unwrap().clone()
    }

    pub fn update_runtime_config(&self, updated: RuntimeConfig) {
        {
            let mut guard = self.runtime.write().unwrap();
            *guard = updated;
        }
        self.push_event("success", "config", "运行期服务端参数已热更新");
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

    pub fn next_connection_id(&self) -> u64 {
        self.next_conn_id.fetch_add(1, Ordering::Relaxed)
    }

    pub fn generate_session_token() -> String {
        let mut bytes = [0u8; 16];
        rand::fill(&mut bytes);
        hex::encode(bytes)
    }

    pub fn is_blocked(&self, device_id: &str, ip: &str) -> bool {
        self.blocked_devices.contains(device_id) || self.blocked_ips.contains(ip)
    }

    pub fn kick_peer(&self, device_id: &str) -> bool {
        if let Some((_, rec)) = self.peers.remove(device_id) {
            let _ = rec.kick_tx.send(true);
            self.push_event(
                "warn",
                "security",
                format!("管理员强制踢出在线设备 {} ({})", device_id, rec.host_name),
            );
            true
        } else {
            false
        }
    }

    pub fn kick_relay(&self, session_token: &str) -> bool {
        if let Some(entry) = self.active_relays.get(session_token) {
            let _ = entry.kill_tx.send(true);
            self.push_event(
                "warn",
                "relay",
                format!(
                    "管理员断开活跃中继会话 {} ({} ↔ {})",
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
        let ev = AuditEvent {
            id: self.next_event_id.fetch_add(1, Ordering::Relaxed),
            timestamp_ms: Utc::now().timestamp_millis(),
            level: level.to_string(),
            category: category.to_string(),
            message: message.into(),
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
        let now = Instant::now();
        let mut out: Vec<PeerSummary> = self
            .peers
            .iter()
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
                    connected_at_ms: p.connected_at_ms,
                    last_seen_ago_secs: now.duration_since(p.last_seen).as_secs(),
                }
            })
            .collect();
        out.sort_by_key(|a| std::cmp::Reverse(a.connected_at_ms));
        out
    }

    pub fn list_active_relays(&self) -> Vec<ActiveRelaySummary> {
        let now = Instant::now();
        let mut out: Vec<ActiveRelaySummary> = self
            .active_relays
            .iter()
            .map(|e| {
                let r = e.value();
                ActiveRelaySummary {
                    session_token: r.session_token.clone(),
                    host_device_id: r.host_device_id.clone(),
                    host_name: r.host_name.clone(),
                    client_device_id: r.client_device_id.clone(),
                    client_name: r.client_name.clone(),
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
        let now = Instant::now();
        self.relay_rooms
            .iter()
            .map(|e| {
                let r = e.value();
                PendingRoomSummary {
                    session_token: r.session_token.clone(),
                    host_device_id: r.host_device_id.clone(),
                    host_name: r.host_name.clone(),
                    client_device_id: r.client_device_id.clone(),
                    client_name: r.client_name.clone(),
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

    pub fn admin_overview(&self) -> AdminOverviewPayload {
        let peers = self.list_peers();
        let mut nat = NatBreakdown {
            open_or_cone: 0,
            symmetric: 0,
            unknown: 0,
        };
        for p in &peers {
            match p.nat_type {
                NatType::OpenOrCone => nat.open_or_cone += 1,
                NatType::Symmetric => nat.symmetric += 1,
                NatType::Unknown => nat.unknown += 1,
            }
        }
        let rt = self.runtime_config();
        let mut blocked_devices: Vec<String> =
            self.blocked_devices.iter().map(|s| s.clone()).collect();
        blocked_devices.sort();
        let mut blocked_ips: Vec<String> = self.blocked_ips.iter().map(|s| s.clone()).collect();
        blocked_ips.sort();

        AdminOverviewPayload {
            stats: self.snapshot(),
            server: ServerEndpointsInfo {
                version: env!("CARGO_PKG_VERSION").to_string(),
                bind_addr: self.config.bind_addr.to_string(),
                signal_port: self.signal_port(),
                stun_primary_port: self.stun_primary_port(),
                stun_secondary_port: self.stun_secondary_port(),
                relay_port: self.relay_port(),
                max_relay_sessions: rt.max_relay_sessions,
                relay_max_mbps_per_session: rt.relay_max_mbps_per_session,
                access_key_enabled: !rt.access_key.is_empty(),
                admin_auth_enabled: !self.config.admin_token.is_empty(),
                tls_enabled: !self.tls_fingerprint.read().unwrap().is_empty(),
                tls_cert_fingerprint: self.tls_fingerprint.read().unwrap().clone(),
            },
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
        for id in expired_peers {
            debug!(device_id = %id, "Removing expired peer due to heartbeat timeout");
            if let Some((_, rec)) = self.peers.remove(&id) {
                let _ = rec.kick_tx.send(true);
                self.push_event("warn", "peer", format!("设备 {} 心跳超时已离线", id));
            }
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
    }
}
