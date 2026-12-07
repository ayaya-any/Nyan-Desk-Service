export type NatType = 'open_or_cone' | 'symmetric' | 'unknown';
export type AccountRole = 'admin' | 'member';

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
  accounts_initialized: boolean;
  admin_auth_enabled: boolean;
  tls_enabled?: boolean;
  tls_cert_fingerprint?: string;
  config_file_path?: string | null;
  database_path?: string | null;
  database_engine?: string | null;
}

export interface AccountsSummary {
  admin_count: number;
  member_total: number;
  member_enabled: number;
  member_disabled: number;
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
  category: 'peer' | 'punch' | 'relay' | 'security' | 'config' | 'account' | string;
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
  owner_account_id?: string | null;
  owner_username?: string | null;
  owner_display_name?: string | null;
  connected_at_ms: number;
  last_seen_ago_secs: number;
}

export interface ActiveRelaySummary {
  session_token: string;
  host_device_id: string;
  host_name: string;
  host_account_id?: string | null;
  host_username?: string | null;
  client_device_id: string;
  client_name: string;
  client_account_id?: string | null;
  client_username?: string | null;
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
  host_account_id?: string | null;
  host_username?: string | null;
  client_device_id: string;
  client_name: string;
  client_account_id?: string | null;
  client_username?: string | null;
  created_at_ms: number;
  age_secs: number;
  relay_notified: boolean;
}

export interface AdminOverviewPayload {
  viewer_role: AccountRole;
  stats: MetricsSnapshot;
  server: ServerEndpointsInfo;
  accounts_summary?: AccountsSummary | null;
  nat_breakdown: NatBreakdown;
  history: TimeSeriesPoint[];
  peers: PeerSummary[];
  active_relays: ActiveRelaySummary[];
  pending_rooms: PendingRoomSummary[];
  recent_events: AuditEvent[];
  blocked_devices: string[];
  blocked_ips: string[];
}

export interface AuthUser {
  id: string;
  username: string;
  display_name: string;
  role: AccountRole;
  auth_mode: 'account' | 'legacy_token' | 'local_open' | string;
  created_at_ms?: number | null;
  last_login_at_ms?: number | null;
  online_device_count?: number | null;
}

export interface AuthStatusResponse {
  auth_required: boolean;
  authenticated: boolean;
  setup_required: boolean;
  legacy_token_enabled: boolean;
  account_count: number;
  version?: string;
  user: AuthUser | null;
}

export interface AuthLoginResponse {
  ok: boolean;
  message: string;
  token: string;
  user: AuthUser;
}

export interface AccountInfo {
  id: string;
  username: string;
  display_name: string;
  role: AccountRole;
  enabled: boolean;
  created_at_ms: number;
  updated_at_ms: number;
  last_login_at_ms: number | null;
  online_device_count: number;
}

export interface AccountsListResponse {
  summary: AccountsSummary;
  accounts: AccountInfo[];
}

export interface CreateAccountRequest {
  username: string;
  display_name?: string;
  password: string;
  enabled?: boolean;
}

export interface UpdateAccountRequest {
  display_name?: string;
  enabled?: boolean;
  password?: string;
}

export interface UpdateProfileRequest {
  display_name?: string;
  current_password?: string;
  new_password?: string;
}

export interface UpdateProfileResponse {
  ok: boolean;
  message: string;
  user: AuthUser;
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
  config_file_path?: string | null;
  database_path: string;
  database_engine: string;
  persisted_to_config: boolean;
}

export interface UpdateConfigRequest {
  max_relay_sessions?: number;
  relay_idle_timeout_secs?: number;
  relay_max_mbps_per_session?: number;
  peer_ttl_secs?: number;
  punch_timeout_ms?: number;
}

export type NavTab =
  | 'overview'
  | 'peers'
  | 'relays'
  | 'accounts'
  | 'security'
  | 'settings'
  | 'profile';
export type ThemeSeed = 'ocean' | 'violet' | 'emerald' | 'rose';
export type ColorMode = 'light' | 'dark';
