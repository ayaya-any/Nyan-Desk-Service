import { useCallback, useEffect, useRef, useState } from 'react';
import {
  Laptop,
  LayoutDashboard,
  LogOut,
  Moon,
  Network,
  Palette,
  RefreshCw,
  Shield,
  Sliders,
  Sun,
} from 'lucide-react';
import { api, setStoredToken, UnauthorizedError } from './api';
import { LoginDialog } from './components/M3Dialog';
import { OverviewPage } from './pages/OverviewPage';
import { PeersPage } from './pages/PeersPage';
import { RelaysPage } from './pages/RelaysPage';
import { SecurityLogsPage } from './pages/SecurityLogsPage';
import { SettingsPage } from './pages/SettingsPage';
import type {
  AdminOverviewPayload,
  ColorMode,
  NavTab,
  ThemeSeed,
} from './types';
import { formatClockTime, formatDuration } from './utils/format';

const SEED_OPTIONS: { id: ThemeSeed; name: string; color: string }[] = [
  { id: 'ocean', name: '海洋蓝', color: '#0B57D0' },
  { id: 'violet', name: '霓虹紫', color: '#6750A4' },
  { id: 'emerald', name: '翡翠青', color: '#006A6A' },
  { id: 'rose', name: '珊瑚绯', color: '#9C4146' },
];

const NAV_META: Record<NavTab, { label: string; subtitle: string }> = {
  overview: {
    label: '运行总览',
    subtitle: '实时遥测、打洞成功率与中继吞吐状态',
  },
  peers: {
    label: '在线设备',
    subtitle: '管理已注册的 Nyan-Desk 客户端与 NAT 拓扑',
  },
  relays: {
    label: '中继与配对',
    subtitle: '实时监控活跃全双工转发通道与待配对房间',
  },
  security: {
    label: '安全与日志',
    subtitle: '结构化审计事件流与动态封禁名单 (ACL)',
  },
  settings: {
    label: '参数热配置',
    subtitle: '在线调整并发上限、带宽限速与接入密钥',
  },
};

function readInitialMode(): ColorMode {
  try {
    const saved = localStorage.getItem('nyan_m3_mode');
    if (saved === 'light' || saved === 'dark') return saved;
  } catch {
    // ignore
  }
  return window.matchMedia?.('(prefers-color-scheme: dark)').matches ? 'dark' : 'light';
}

function readInitialSeed(): ThemeSeed {
  try {
    const saved = localStorage.getItem('nyan_m3_seed');
    if (saved === 'ocean' || saved === 'violet' || saved === 'emerald' || saved === 'rose') {
      return saved;
    }
  } catch {
    // ignore
  }
  return 'ocean';
}

export function App() {
  const [tab, setTab] = useState<NavTab>('overview');
  const [mode, setMode] = useState<ColorMode>(readInitialMode);
  const [seed, setSeed] = useState<ThemeSeed>(readInitialSeed);
  const [paletteOpen, setPaletteOpen] = useState(false);

  const [authChecked, setAuthChecked] = useState(false);
  const [authRequired, setAuthRequired] = useState(false);
  const [authenticated, setAuthenticated] = useState(false);

  const [overview, setOverview] = useState<AdminOverviewPayload | null>(null);
  const [streamState, setStreamState] = useState<'connecting' | 'live' | 'offline'>('connecting');
  const [lastUpdatedMs, setLastUpdatedMs] = useState<number | null>(null);
  const [refreshing, setRefreshing] = useState(false);

  const [snack, setSnack] = useState<string | null>(null);
  const snackTimerRef = useRef<number | null>(null);

  const notify = useCallback((msg: string) => {
    setSnack(msg);
    if (snackTimerRef.current) window.clearTimeout(snackTimerRef.current);
    snackTimerRef.current = window.setTimeout(() => setSnack(null), 3200);
  }, []);

  // Apply Material You Dynamic Theme attributes to <html>
  useEffect(() => {
    const el = document.documentElement;
    el.setAttribute('data-mode', mode);
    el.setAttribute('data-seed', seed);
    try {
      localStorage.setItem('nyan_m3_mode', mode);
      localStorage.setItem('nyan_m3_seed', seed);
    } catch {
      // ignore
    }
  }, [mode, seed]);

  // Close palette popover on outside click
  useEffect(() => {
    if (!paletteOpen) return;
    const handler = () => setPaletteOpen(false);
    window.addEventListener('click', handler);
    return () => window.removeEventListener('click', handler);
  }, [paletteOpen]);

  // Check initial auth status
  const checkAuth = useCallback(async () => {
    try {
      const status = await api.getAuthStatus();
      setAuthRequired(status.auth_required);
      setAuthenticated(status.authenticated);
    } catch {
      setAuthRequired(false);
      setAuthenticated(true);
    } finally {
      setAuthChecked(true);
    }
  }, []);

  useEffect(() => {
    void checkAuth();
  }, [checkAuth]);

  const fetchOverviewOnce = useCallback(async (manual = false) => {
    if (manual) setRefreshing(true);
    try {
      const payload = await api.getOverview();
      setOverview(payload);
      setLastUpdatedMs(Date.now());
      if (manual) notify('已同步最新服务端快照');
    } catch (err) {
      if (err instanceof UnauthorizedError) {
        setAuthenticated(false);
        setAuthRequired(true);
      } else if (manual) {
        notify(err instanceof Error ? err.message : '拉取状态失败');
      }
    } finally {
      if (manual) setRefreshing(false);
    }
  }, [notify]);

  // Subscribe to SSE stream when authenticated
  useEffect(() => {
    if (!authChecked || !authenticated) return;

    let closed = false;
    void fetchOverviewOnce(false);
    setStreamState('connecting');

    const es = api.createEventSource();

    es.addEventListener('overview', (evt) => {
      if (closed) return;
      try {
        const parsed = JSON.parse((evt as MessageEvent<string>).data) as AdminOverviewPayload;
        setOverview(parsed);
        setLastUpdatedMs(Date.now());
        setStreamState('live');
      } catch {
        // ignore malformed event
      }
    });

    es.onopen = () => {
      if (!closed) setStreamState('live');
    };

    es.onerror = () => {
      if (!closed) setStreamState('offline');
    };

    return () => {
      closed = true;
      es.close();
    };
  }, [authChecked, authenticated, fetchOverviewOnce]);

  const handleLogin = async (token: string) => {
    await api.login(token);
    setAuthenticated(true);
    notify('管理员身份验证通过');
  };

  const handleLogout = () => {
    setStoredToken('');
    setAuthenticated(false);
    setOverview(null);
    notify('已退出管理会话');
  };

  const navItems: {
    id: NavTab;
    label: string;
    icon: typeof LayoutDashboard;
    badge?: number;
  }[] = [
    { id: 'overview', label: '运行总览', icon: LayoutDashboard },
    { id: 'peers', label: '在线设备', icon: Laptop, badge: overview?.stats.online_peers },
    {
      id: 'relays',
      label: '中继与配对',
      icon: Network,
      badge: overview?.stats.active_relay_sessions,
    },
    { id: 'security', label: '安全与日志', icon: Shield },
    { id: 'settings', label: '参数热配置', icon: Sliders },
  ];

  const needsLogin = authChecked && authRequired && !authenticated;

  return (
    <div className="m3-shell">
      {/* Desktop M3 Navigation Drawer */}
      <aside className="m3-nav-drawer" aria-label="主导航">
        <div className="m3-brand">
          <div className="m3-brand-icon m3-brand-icon--mascot">
            <img
              src="/nyan-service-logo.png"
              alt="Nyan-Desk Service"
              className="m3-brand-logo-img"
              width={50}
              height={50}
            />
          </div>
          <div>
            <div className="m3-brand-title">Nyan-Desk Service</div>
            <div className="m3-brand-sub">
              {overview ? `v${overview.server.version} · M3 Console` : 'Material 3 控制台'}
            </div>
          </div>
        </div>

        <nav className="m3-nav-list">
          {navItems.map((item) => {
            const Icon = item.icon;
            const active = tab === item.id;
            return (
              <button
                key={item.id}
                type="button"
                className={`m3-nav-item ${active ? 'active' : ''}`}
                onClick={() => setTab(item.id)}
              >
                <Icon size={20} />
                <span>{item.label}</span>
                {typeof item.badge === 'number' && item.badge > 0 && (
                  <span className="m3-nav-badge">{item.badge}</span>
                )}
              </button>
            );
          })}
        </nav>

        {overview && (
          <div className="m3-nav-footer">
            <div style={{ display: 'flex', justifyContent: 'space-between' }}>
              <span>运行时长</span>
              <strong className="tabular" style={{ color: 'var(--md-sys-color-on-surface)' }}>
                {formatDuration(overview.stats.uptime_secs)}
              </strong>
            </div>
            <div style={{ display: 'flex', justifyContent: 'space-between' }}>
              <span>信令 / 中继端口</span>
              <span className="mono">
                {overview.server.signal_port} / {overview.server.relay_port}
              </span>
            </div>
          </div>
        )}
      </aside>

      {/* Main Content Area */}
      <div className="m3-main">
        <header className="m3-topbar">
          <div className="m3-topbar-title">
            <h1>{NAV_META[tab].label}</h1>
            <span className="m3-topbar-subtitle">{NAV_META[tab].subtitle}</span>
          </div>

          <div className="m3-topbar-actions">
            {/* Live SSE Status Pill */}
            <span
              className={`m3-pill ${
                streamState === 'live'
                  ? 'success'
                  : streamState === 'connecting'
                    ? 'primary'
                    : 'warning'
              }`}
              title={
                lastUpdatedMs
                  ? `最近推送：${formatClockTime(lastUpdatedMs)}`
                  : '等待服务端推送'
              }
            >
              <span className={`m3-dot ${streamState === 'live' ? 'pulse' : ''}`} />
              {streamState === 'live'
                ? `实时推送${lastUpdatedMs ? ` · ${formatClockTime(lastUpdatedMs)}` : ''}`
                : streamState === 'connecting'
                  ? '正在建立 SSE…'
                  : '重连中…'}
            </span>

            {/* Manual Refresh */}
            <button
              type="button"
              className="m3-icon-btn"
              onClick={() => void fetchOverviewOnce(true)}
              title="立即刷新"
              aria-label="立即刷新"
            >
              <RefreshCw
                size={18}
                style={{
                  transition: 'transform 400ms ease',
                  transform: refreshing ? 'rotate(360deg)' : undefined,
                }}
              />
            </button>

            {/* Material You Dynamic Seed Color Picker */}
            <div
              className="m3-popover-anchor"
              onClick={(e) => e.stopPropagation()}
            >
              <button
                type="button"
                className="m3-icon-btn"
                onClick={() => setPaletteOpen((o) => !o)}
                title="Material You 动态主题色"
                aria-label="切换动态主题色"
              >
                <Palette size={18} />
              </button>

              {paletteOpen && (
                <div className="m3-popover" role="menu">
                  <div style={{ fontSize: 12.5, fontWeight: 600 }}>Material You 动态色彩</div>
                  <div className="m3-swatch-grid">
                    {SEED_OPTIONS.map((opt) => (
                      <button
                        key={opt.id}
                        type="button"
                        className={`m3-swatch-btn ${seed === opt.id ? 'active' : ''}`}
                        onClick={() => {
                          setSeed(opt.id);
                          setPaletteOpen(false);
                        }}
                      >
                        <span className="m3-swatch-dot" style={{ backgroundColor: opt.color }} />
                        <span>{opt.name}</span>
                      </button>
                    ))}
                  </div>
                </div>
              )}
            </div>

            {/* Light / Dark Mode Toggle */}
            <button
              type="button"
              className="m3-icon-btn"
              onClick={() => setMode((m) => (m === 'light' ? 'dark' : 'light'))}
              title={mode === 'light' ? '切换深色模式' : '切换浅色模式'}
              aria-label="切换明暗主题"
            >
              {mode === 'light' ? <Moon size={18} /> : <Sun size={18} />}
            </button>

            {/* Sign Out if Admin Token Enabled */}
            {authRequired && authenticated && (
              <button
                type="button"
                className="m3-icon-btn"
                onClick={handleLogout}
                title="退出登录"
                aria-label="退出管理员登录"
              >
                <LogOut size={18} />
              </button>
            )}
          </div>
        </header>

        <main className="m3-content">
          {!overview ? (
            <div className="m3-card">
              <div className="m3-empty">
                <img
                  src="/nyan-service-logo.png"
                  alt="Nyan-Desk Service"
                  width={68}
                  height={68}
                  style={{ objectFit: 'contain', filter: 'drop-shadow(0 4px 10px rgba(15, 23, 42, 0.16))' }}
                />
                <div style={{ fontWeight: 600 }}>
                  {needsLogin ? '等待管理员验证…' : '正在连接 Nyan-Desk-Service 遥测接口…'}
                </div>
              </div>
            </div>
          ) : (
            <>
              {tab === 'overview' && <OverviewPage data={overview} onNavigate={setTab} />}
              {tab === 'peers' && (
                <PeersPage
                  peers={overview.peers}
                  onRefresh={() => void fetchOverviewOnce(false)}
                  onNotify={notify}
                />
              )}
              {tab === 'relays' && (
                <RelaysPage
                  activeRelays={overview.active_relays}
                  pendingRooms={overview.pending_rooms}
                  maxRelays={overview.server.max_relay_sessions}
                  maxMbpsPerSession={overview.server.relay_max_mbps_per_session}
                  onRefresh={() => void fetchOverviewOnce(false)}
                  onNotify={notify}
                />
              )}
              {tab === 'security' && (
                <SecurityLogsPage
                  events={overview.recent_events}
                  blockedDevices={overview.blocked_devices}
                  blockedIps={overview.blocked_ips}
                  onRefresh={() => void fetchOverviewOnce(false)}
                  onNotify={notify}
                />
              )}
              {tab === 'settings' && (
                <SettingsPage
                  onSaved={() => void fetchOverviewOnce(false)}
                  onNotify={notify}
                />
              )}
            </>
          )}
        </main>
      </div>

      {/* Mobile Bottom M3 Navigation Bar */}
      <nav className="m3-mobile-nav" aria-label="移动端底部导航">
        {navItems.map((item) => {
          const Icon = item.icon;
          const active = tab === item.id;
          return (
            <button
              key={item.id}
              type="button"
              className={`m3-mobile-nav-btn ${active ? 'active' : ''}`}
              onClick={() => setTab(item.id)}
            >
              <span className="m3-mobile-nav-pill">
                <Icon size={20} />
              </span>
              <span>{item.label}</span>
            </button>
          );
        })}
      </nav>

      {/* Login Gate */}
      {needsLogin && <LoginDialog onLogin={handleLogin} />}

      {/* M3 Snackbar */}
      {snack && (
        <div className="m3-snackbar" role="status" aria-live="polite">
          {snack}
        </div>
      )}
    </div>
  );
}
export default App;
