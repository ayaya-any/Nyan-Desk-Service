import {
  Activity,
  ArrowRight,
  Cpu,
  Gauge,
  Globe,
  HardDrive,
  Laptop,
  Lock,
  Network,
  Radio,
  ShieldCheck,
  UserCheck,
  Users,
  Zap,
} from 'lucide-react';
import { ThroughputChart } from '../components/ThroughputChart';
import type { AdminOverviewPayload, AuthUser, NavTab } from '../types';
import {
  formatBps,
  formatBytes,
  formatClockTime,
  formatDuration,
} from '../utils/format';

interface OverviewPageProps {
  data: AdminOverviewPayload;
  user: AuthUser | null;
  onNavigate: (tab: NavTab) => void;
}

export function OverviewPage({ data, user, onNavigate }: OverviewPageProps) {
  const { stats, server, nat_breakdown, history, recent_events, accounts_summary } = data;
  const isMemberView = data.viewer_role === 'member';

  if (isMemberView) {
    return (
      <>
        <section className="m3-grid-4" aria-label="成员工作台指标">
          <div className="m3-kpi">
            <div className="m3-kpi-top">
              <span className="m3-kpi-label">我名下的在线设备</span>
              <div className="m3-kpi-icon">
                <Laptop size={20} />
              </div>
            </div>
            <div className="m3-kpi-value">{stats.online_peers}</div>
            <div className="m3-kpi-sub">
              <span>
                Cone {nat_breakdown.open_or_cone} · Sym {nat_breakdown.symmetric}
              </span>
              <button
                type="button"
                className="m3-btn m3-btn-text m3-btn-sm"
                style={{ height: 26, padding: '0 8px' }}
                onClick={() => onNavigate('peers')}
              >
                管理 <ArrowRight size={13} />
              </button>
            </div>
          </div>

          <div className="m3-kpi">
            <div className="m3-kpi-top">
              <span className="m3-kpi-label">我的活跃中继</span>
              <div className="m3-kpi-icon tertiary">
                <Network size={20} />
              </div>
            </div>
            <div className="m3-kpi-value">{stats.active_relay_sessions}</div>
            <div className="m3-kpi-sub">
              <span>待配对房间 {stats.pending_rooms}</span>
              <button
                type="button"
                className="m3-btn m3-btn-text m3-btn-sm"
                style={{ height: 26, padding: '0 8px' }}
                onClick={() => onNavigate('relays')}
              >
                查看 <ArrowRight size={13} />
              </button>
            </div>
          </div>

          <div className="m3-kpi">
            <div className="m3-kpi-top">
              <span className="m3-kpi-label">活跃中继累计流量</span>
              <div className="m3-kpi-icon secondary">
                <Gauge size={20} />
              </div>
            </div>
            <div className="m3-kpi-value" style={{ fontSize: 24, paddingTop: 4 }}>
              {formatBytes(stats.total_relayed_bytes)}
            </div>
            <div className="m3-kpi-sub">
              <span>单会话限速 {server.relay_max_mbps_per_session > 0 ? `${server.relay_max_mbps_per_session} Mbps` : '不限速'}</span>
            </div>
          </div>

          <div className="m3-kpi">
            <div className="m3-kpi-top">
              <span className="m3-kpi-label">成员账号状态</span>
              <div className="m3-kpi-icon success">
                <UserCheck size={20} />
              </div>
            </div>
            <div className="m3-kpi-value" style={{ fontSize: 22, paddingTop: 6 }}>
              {user?.display_name || user?.username || '普通成员'}
            </div>
            <div className="m3-kpi-sub">
              <span className="mono">@{user?.username}</span>
              <button
                type="button"
                className="m3-btn m3-btn-text m3-btn-sm"
                style={{ height: 26, padding: '0 8px' }}
                onClick={() => onNavigate('profile')}
              >
                账号设置 <ArrowRight size={13} />
              </button>
            </div>
          </div>
        </section>

        <section className="m3-grid-2">
          <div className="m3-card">
            <div className="m3-card-header">
              <div>
                <h2 className="m3-card-title">
                  <Cpu size={18} />
                  中继服务器接入信息
                </h2>
                <p className="m3-card-desc">
                  在 Nyan-Desk Windows / Android 客户端配置以下中继服务后，即可使用当前普通成员账号登录
                </p>
              </div>
            </div>

            <div
              style={{
                display: 'grid',
                gridTemplateColumns: 'repeat(2, minmax(0, 1fr))',
                gap: 10,
              }}
            >
              <div className="m3-card-tonal" style={{ padding: '12px 14px', borderRadius: 16 }}>
                <div style={{ fontSize: 12, color: 'var(--md-sys-color-on-surface-variant)' }}>
                  信令端口 TCP
                </div>
                <div className="mono" style={{ fontSize: 16, fontWeight: 700, marginTop: 2 }}>
                  :{server.signal_port}
                </div>
              </div>
              <div className="m3-card-tonal" style={{ padding: '12px 14px', borderRadius: 16 }}>
                <div style={{ fontSize: 12, color: 'var(--md-sys-color-on-surface-variant)' }}>
                  中继转发端口 TCP
                </div>
                <div className="mono" style={{ fontSize: 16, fontWeight: 700, marginTop: 2 }}>
                  :{server.relay_port}
                </div>
              </div>
              <div className="m3-card-tonal" style={{ padding: '12px 14px', borderRadius: 16 }}>
                <div style={{ fontSize: 12, color: 'var(--md-sys-color-on-surface-variant)' }}>
                  UDP STUN 双端口
                </div>
                <div className="mono" style={{ fontSize: 16, fontWeight: 700, marginTop: 2 }}>
                  {server.stun_primary_port} / {server.stun_secondary_port}
                </div>
              </div>
              <div className="m3-card-tonal" style={{ padding: '12px 14px', borderRadius: 16 }}>
                <div style={{ fontSize: 12, color: 'var(--md-sys-color-on-surface-variant)' }}>
                  传输安全策略
                </div>
                <div style={{ fontSize: 14, fontWeight: 700, marginTop: 4 }}>
                  {server.tls_enabled ? 'TLS 1.3 加密' : '标准信令'} ·{' '}
                  {server.require_account_auth ? '强制账号登录' : '支持账号绑定'}
                </div>
              </div>
            </div>
          </div>

          <div className="m3-card">
            <div className="m3-card-header">
              <div>
                <h2 className="m3-card-title">
                  <Laptop size={18} />
                  我名下的最近在线设备
                </h2>
                <p className="m3-card-desc">在客户端登录普通成员账号后，设备会自动归属到您的工作台</p>
              </div>
              <button
                type="button"
                className="m3-btn m3-btn-text m3-btn-sm"
                onClick={() => onNavigate('peers')}
              >
                全部设备 <ArrowRight size={14} />
              </button>
            </div>
            {data.peers.length === 0 ? (
              <div className="m3-empty" style={{ padding: '24px 12px' }}>
                <Laptop size={26} />
                <span>您当前没有在线客户端设备</span>
              </div>
            ) : (
              <div style={{ display: 'flex', flexDirection: 'column', gap: 10 }}>
                {data.peers.slice(0, 5).map((p) => (
                  <div
                    key={p.device_id}
                    className="m3-card-tonal"
                    style={{
                      padding: '10px 14px',
                      borderRadius: 14,
                      display: 'flex',
                      alignItems: 'center',
                      justifyContent: 'space-between',
                      gap: 10,
                    }}
                  >
                    <div>
                      <div style={{ fontWeight: 600, fontSize: 13.5 }}>{p.host_name}</div>
                      <div className="mono" style={{ fontSize: 12, color: 'var(--md-sys-color-on-surface-variant)' }}>
                        {p.device_id} · {p.observed_ip}
                      </div>
                    </div>
                    <span className={`m3-pill ${p.host_enabled ? 'primary' : ''}`}>
                      {p.host_enabled ? '可被控' : '仅主控'}
                    </span>
                  </div>
                ))}
              </div>
            )}
          </div>
        </section>
      </>
    );
  }

  const punchTotal = stats.total_punch_attempts;
  const punchRate =
    punchTotal > 0 ? Math.round((stats.total_punch_successes / punchTotal) * 100) : null;

  const maxRelays = Math.max(server.max_relay_sessions, 1);
  const relayUtilPct = Math.min(100, Math.round((stats.active_relay_sessions / maxRelays) * 100));

  const natTotal = Math.max(
    nat_breakdown.open_or_cone + nat_breakdown.symmetric + nat_breakdown.unknown,
    1,
  );
  const conePct = Math.round((nat_breakdown.open_or_cone / natTotal) * 100);
  const symPct = Math.round((nat_breakdown.symmetric / natTotal) * 100);
  const unkPct = Math.max(0, 100 - conePct - symPct);

  const p2pVsRelayTotal = stats.total_punch_successes + stats.total_relay_fallbacks;
  const p2pShare =
    p2pVsRelayTotal > 0
      ? Math.round((stats.total_punch_successes / p2pVsRelayTotal) * 100)
      : 0;

  return (
    <>
      {/* 4 Tonal KPI Cards */}
      <section className="m3-grid-4" aria-label="核心运行指标">
        <div className="m3-kpi">
          <div className="m3-kpi-top">
            <span className="m3-kpi-label">在线注册设备</span>
            <div className="m3-kpi-icon">
              <Laptop size={20} />
            </div>
          </div>
          <div className="m3-kpi-value">{stats.online_peers}</div>
          <div className="m3-kpi-sub">
            <span>
              Cone {nat_breakdown.open_or_cone} · Sym {nat_breakdown.symmetric}
            </span>
            <button
              type="button"
              className="m3-btn m3-btn-text m3-btn-sm"
              style={{ height: 26, padding: '0 8px' }}
              onClick={() => onNavigate('peers')}
            >
              查看 <ArrowRight size={13} />
            </button>
          </div>
        </div>

        <div className="m3-kpi">
          <div className="m3-kpi-top">
            <span className="m3-kpi-label">活跃中继转发</span>
            <div className="m3-kpi-icon tertiary">
              <Network size={20} />
            </div>
          </div>
          <div className="m3-kpi-value">
            {stats.active_relay_sessions}
            <span
              style={{
                fontSize: 15,
                fontWeight: 500,
                color: 'var(--md-sys-color-on-surface-variant)',
                marginLeft: 6,
              }}
            >
              / {server.max_relay_sessions}
            </span>
          </div>
          <div className="m3-progress-track" aria-label="中继容量占用">
            <div
              className={`m3-progress-fill ${relayUtilPct >= 80 ? 'warning' : 'tertiary'}`}
              style={{ width: `${relayUtilPct}%` }}
            />
          </div>
          <div className="m3-kpi-sub">
            <span>待配对房间 {stats.pending_rooms}</span>
            <span>累计 {stats.total_relay_sessions} 次</span>
          </div>
        </div>

        <div className="m3-kpi">
          <div className="m3-kpi-top">
            <span className="m3-kpi-label">P2P UDP 打洞成功率</span>
            <div className="m3-kpi-icon success">
              <Zap size={20} />
            </div>
          </div>
          <div className="m3-kpi-value">{punchRate !== null ? `${punchRate}%` : '—'}</div>
          <div className="m3-kpi-sub">
            <span>
              成功 {stats.total_punch_successes} / 尝试 {stats.total_punch_attempts}
            </span>
            <span>回落 {stats.total_relay_fallbacks}</span>
          </div>
        </div>

        <div className="m3-kpi">
          <div className="m3-kpi-top">
            <span className="m3-kpi-label">实时转发速率</span>
            <div className="m3-kpi-icon secondary">
              <Gauge size={20} />
            </div>
          </div>
          <div className="m3-kpi-value" style={{ fontSize: 24, paddingTop: 4 }}>
            {formatBps(stats.current_bps)}
          </div>
          <div className="m3-kpi-sub">
            <span>累计转发 {formatBytes(stats.total_relayed_bytes)}</span>
            <span>STUN {stats.total_stun_probes}</span>
          </div>
        </div>
      </section>

      {/* Main Chart + Side Topology & Endpoints */}
      <section className="m3-grid-main-side">
        <ThroughputChart history={history} />

        <div className="m3-card" style={{ display: 'flex', flexDirection: 'column', gap: 18 }}>
          <div className="m3-card-header" style={{ marginBottom: 0 }}>
            <div>
              <h2 className="m3-card-title">
                <Globe size={18} />
                NAT 拓扑与直连效率
              </h2>
              <p className="m3-card-desc">双端口反射探测实时统计</p>
            </div>
          </div>

          {/* NAT Distribution Bar */}
          <div style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
            <div
              style={{
                display: 'flex',
                justifyContent: 'space-between',
                fontSize: 13,
                fontWeight: 500,
              }}
            >
              <span>在线设备 NAT 类型分布</span>
              <span className="tabular">{stats.online_peers} 台</span>
            </div>
            <div
              style={{
                display: 'flex',
                height: 12,
                borderRadius: 9999,
                overflow: 'hidden',
                backgroundColor: 'var(--md-sys-color-surface-container-highest)',
                gap: 2,
              }}
            >
              {stats.online_peers > 0 ? (
                <>
                  <div
                    style={{
                      width: `${conePct}%`,
                      backgroundColor: 'var(--md-sys-color-success)',
                    }}
                    title={`Open / Cone: ${nat_breakdown.open_or_cone}`}
                  />
                  <div
                    style={{
                      width: `${symPct}%`,
                      backgroundColor: 'var(--md-sys-color-warning)',
                    }}
                    title={`Symmetric: ${nat_breakdown.symmetric}`}
                  />
                  <div
                    style={{
                      width: `${unkPct}%`,
                      backgroundColor: 'var(--md-sys-color-outline)',
                    }}
                    title={`Unknown: ${nat_breakdown.unknown}`}
                  />
                </>
              ) : null}
            </div>
            <div
              style={{
                display: 'flex',
                flexWrap: 'wrap',
                gap: 12,
                fontSize: 12,
                color: 'var(--md-sys-color-on-surface-variant)',
              }}
            >
              <span>● Cone/Open: {nat_breakdown.open_or_cone}</span>
              <span>● Symmetric: {nat_breakdown.symmetric}</span>
              <span>● 未探测: {nat_breakdown.unknown}</span>
            </div>
          </div>

          {/* P2P vs Relay ratio */}
          <div
            className="m3-card-tonal"
            style={{ padding: '14px 16px', borderRadius: 18, display: 'flex', flexDirection: 'column', gap: 8 }}
          >
            <div style={{ display: 'flex', justifyContent: 'space-between', fontSize: 13 }}>
              <span style={{ fontWeight: 600 }}>直连 vs 中继回落</span>
              <span className="mono" style={{ color: 'var(--md-sys-color-primary)', fontWeight: 600 }}>
                {p2pVsRelayTotal > 0 ? `P2P ${p2pShare}%` : '暂无连接记录'}
              </span>
            </div>
            <div className="m3-progress-track">
              <div className="m3-progress-fill" style={{ width: `${p2pShare}%` }} />
            </div>
            <div
              style={{
                display: 'flex',
                justifyContent: 'space-between',
                fontSize: 12,
                color: 'var(--md-sys-color-on-surface-variant)',
              }}
            >
              <span>UDP 打洞直连 {stats.total_punch_successes} 次</span>
              <span>TCP 中继回落 {stats.total_relay_fallbacks} 次</span>
            </div>
          </div>

          {/* Security Quick Status */}
          <div style={{ display: 'flex', flexWrap: 'wrap', gap: 8, marginTop: 'auto' }}>
            <span className={`m3-pill ${server.require_account_auth ? 'success' : 'primary'}`}>
              <Users size={13} />
              {server.require_account_auth ? '客户端强制账号登录' : '客户端可选账号登录'}
            </span>
            {accounts_summary && (
              <button
                type="button"
                className="m3-pill"
                style={{ cursor: 'pointer', border: 'none' }}
                onClick={() => onNavigate('accounts')}
              >
                <UserCheck size={13} />
                普通成员 {accounts_summary.member_enabled}/{accounts_summary.member_total}
              </button>
            )}
            <span className={`m3-pill ${server.access_key_enabled ? 'success' : 'warning'}`}>
              <Lock size={13} />
              {server.access_key_enabled ? '已启用接入密钥' : '未设接入密钥'}
            </span>
            <span className={`m3-pill ${server.admin_auth_enabled ? 'primary' : ''}`}>
              <ShieldCheck size={13} />
              {server.accounts_initialized ? '账号体系已启用' : server.admin_auth_enabled ? '管理令牌已启用' : '后台免令牌'}
            </span>
            <span
              className={`m3-pill ${server.tls_enabled ? 'success' : ''}`}
              title={server.tls_cert_fingerprint || '未启用 TLS'}
            >
              <Lock size={13} />
              {server.tls_enabled ? 'TLS 1.3 已启用' : '明文信令'}
            </span>
            {stats.total_rejected_auths > 0 && (
              <span className="m3-pill error">拦截异常鉴权 {stats.total_rejected_auths}</span>
            )}
          </div>
        </div>
      </section>

      {/* Bottom: Service Endpoints & Recent Activity */}
      <section className="m3-grid-2">
        <div className="m3-card">
          <div className="m3-card-header">
            <div>
              <h2 className="m3-card-title">
                <Cpu size={18} />
                服务端点与运行状态
              </h2>
              <p className="m3-card-desc">
                Nyan-Desk-Service v{server.version} · 已持续运行 {formatDuration(stats.uptime_secs)}
              </p>
            </div>
            <button
              type="button"
              className="m3-btn m3-btn-tonal m3-btn-sm"
              onClick={() => onNavigate('settings')}
            >
              热调整参数
            </button>
          </div>

          <div
            style={{
              display: 'grid',
              gridTemplateColumns: 'repeat(2, minmax(0, 1fr))',
              gap: 10,
            }}
          >
            <div className="m3-card-tonal" style={{ padding: '12px 14px', borderRadius: 16 }}>
              <div style={{ fontSize: 12, color: 'var(--md-sys-color-on-surface-variant)' }}>
                信令协调 TCP
              </div>
              <div className="mono" style={{ fontSize: 16, fontWeight: 700, marginTop: 2 }}>
                {server.bind_addr}:{server.signal_port}
              </div>
            </div>

            <div className="m3-card-tonal" style={{ padding: '12px 14px', borderRadius: 16 }}>
              <div style={{ fontSize: 12, color: 'var(--md-sys-color-on-surface-variant)' }}>
                流式转发 Relay TCP
              </div>
              <div className="mono" style={{ fontSize: 16, fontWeight: 700, marginTop: 2 }}>
                {server.bind_addr}:{server.relay_port}
              </div>
            </div>

            <div className="m3-card-tonal" style={{ padding: '12px 14px', borderRadius: 16 }}>
              <div style={{ fontSize: 12, color: 'var(--md-sys-color-on-surface-variant)' }}>
                UDP STUN 双端口
              </div>
              <div className="mono" style={{ fontSize: 16, fontWeight: 700, marginTop: 2 }}>
                {server.stun_primary_port} / {server.stun_secondary_port}
              </div>
            </div>

            <div className="m3-card-tonal" style={{ padding: '12px 14px', borderRadius: 16 }}>
              <div style={{ fontSize: 12, color: 'var(--md-sys-color-on-surface-variant)' }}>
                单会话限速上限
              </div>
              <div className="mono" style={{ fontSize: 16, fontWeight: 700, marginTop: 2 }}>
                {server.relay_max_mbps_per_session > 0
                  ? `${server.relay_max_mbps_per_session} Mbps`
                  : '无上限'}
              </div>
            </div>
          </div>
        </div>

        <div className="m3-card">
          <div className="m3-card-header">
            <div>
              <h2 className="m3-card-title">
                <Radio size={18} />
                最近事件动态
              </h2>
              <p className="m3-card-desc">实时捕获注册、打洞、转发与风控审计日志</p>
            </div>
            <button
              type="button"
              className="m3-btn m3-btn-text m3-btn-sm"
              onClick={() => onNavigate('security')}
            >
              全部日志 <ArrowRight size={14} />
            </button>
          </div>

          {recent_events.length === 0 ? (
            <div className="m3-empty" style={{ padding: '24px 12px' }}>
              <HardDrive size={26} />
              <span>暂无审计事件</span>
            </div>
          ) : (
            <div style={{ display: 'flex', flexDirection: 'column', gap: 10 }}>
              {recent_events.slice(0, 6).map((ev) => (
                <div
                  key={ev.id}
                  style={{
                    display: 'flex',
                    alignItems: 'center',
                    gap: 10,
                    fontSize: 13,
                    padding: '8px 12px',
                    borderRadius: 14,
                    backgroundColor: 'var(--md-sys-color-surface-container-low)',
                  }}
                >
                  <span
                    className={`m3-pill ${
                      ev.level === 'success'
                        ? 'success'
                        : ev.level === 'warn'
                          ? 'warning'
                          : ev.level === 'error'
                            ? 'error'
                            : 'primary'
                    }`}
                    style={{ height: 24, padding: '0 9px', fontSize: 11 }}
                  >
                    <Activity size={11} />
                    {ev.category}
                  </span>
                  <span
                    style={{
                      flex: 1,
                      minWidth: 0,
                      overflow: 'hidden',
                      textOverflow: 'ellipsis',
                      whiteSpace: 'nowrap',
                    }}
                    title={ev.message}
                  >
                    {ev.message}
                  </span>
                  <span
                    className="mono"
                    style={{
                      fontSize: 11.5,
                      color: 'var(--md-sys-color-on-surface-variant)',
                      flexShrink: 0,
                    }}
                  >
                    {formatClockTime(ev.timestamp_ms)}
                  </span>
                </div>
              ))}
            </div>
          )}
        </div>
      </section>
    </>
  );
}
