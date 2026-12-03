export type NatType = 'open_or_cone' | 'symmetric' | 'unknown';

export interface MetricsSnapshot {
  uptime_secs: number;
  online_peers: number;
  pending_rooms: number;
  active_relay_sessions: number;
  total_relay_sessions: number;
  total_punch_attempts: number;
  total_punch_successes: number;
  total_relay_fallbacks: number;
  total_relayed_bytes: number;
  total_stun_probes: number;
  total_rejected_auths: number;
  current_bps: number;
}

export interface ServerEndpointsInfo {
  version: string;
  bind_addr: string;
  signal_port: number;
  stun_primary_port: number;
  stun_secondary_port: number;
  relay_port: number;
  max_relay_sessions: number;
  relay_max_mbps_per_session: number;
  access_key_enabled: boolean;
  admin_auth_enabled: boolean;
  tls_enabled?: boolean;
  tls_cert_fingerprint?: string;
}

export interface NatBreakdown {
  open_or_cone: number;
  symmetric: number;
  unknown: number;
}

export interface TimeSeriesPoint {
  timestamp_ms: number;
  bytes_per_sec: number;
  online_peers: number;
  active_relays: number;
  stun_per_sec: number;
}

export interface AuditEvent {
  id: number;
  timestamp_ms: number;
  level: 'info' | 'success' | 'warn' | 'error' | string;
  category: 'peer' | 'punch' | 'relay' | 'security' | 'config' | string;
  message: string;
}

export interface PeerSummary {
  device_id: string;
  host_name: string;
  host_enabled: boolean;
  observed_ip: string;
  tcp_listen_port: number;
  local_ips: string[];
  udp_local_port: number;
  public_udp_addr: string | null;
  nat_type: NatType;
  connected_at_ms: number;
  last_seen_ago_secs: number;
}

export interface ActiveRelaySummary {
  session_token: string;
  host_device_id: string;
  host_name: string;
  client_device_id: string;
  client_name: string;
  host_addr: string;
  client_addr: string;
  started_at_ms: number;
  duration_secs: number;
  bytes_h2c: number;
  bytes_c2h: number;
}

export interface PendingRoomSummary {
  session_token: string;
  host_device_id: string;
  host_name: string;
  client_device_id: string;
  client_name: string;
  created_at_ms: number;
  age_secs: number;
  relay_notified: boolean;
}

export interface AdminOverviewPayload {
  stats: MetricsSnapshot;
  server: ServerEndpointsInfo;
  nat_breakdown: NatBreakdown;
  history: TimeSeriesPoint[];
  peers: PeerSummary[];
  active_relays: ActiveRelaySummary[];
  pending_rooms: PendingRoomSummary[];
  recent_events: AuditEvent[];
  blocked_devices: string[];
  blocked_ips: string[];
}

export interface AuthStatusResponse {
  auth_required: boolean;
  authenticated: boolean;
}

export interface ActionResponse {
  ok: boolean;
  message: string;
}

export interface ConfigResponse {
  max_relay_sessions: number;
  relay_idle_timeout_secs: number;
  relay_max_mbps_per_session: number;
  peer_ttl_secs: number;
  punch_timeout_ms: number;
  access_key_set: boolean;
  access_key_preview: string;
}

export interface UpdateConfigRequest {
  max_relay_sessions?: number;
  relay_idle_timeout_secs?: number;
  relay_max_mbps_per_session?: number;
  peer_ttl_secs?: number;
  punch_timeout_ms?: number;
  access_key?: string;
}

export type NavTab = 'overview' | 'peers' | 'relays' | 'security' | 'settings';
export type ThemeSeed = 'ocean' | 'violet' | 'emerald' | 'rose';
export type ColorMode = 'light' | 'dark';
