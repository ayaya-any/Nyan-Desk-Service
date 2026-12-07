import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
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
  UserCircle,
  Users,
} from 'lucide-react';
import { api, setStoredToken, UnauthorizedError } from './api';
import { AccountsPage } from './pages/AccountsPage';
import { LoginPage } from './pages/LoginPage';
import { OverviewPage } from './pages/OverviewPage';
import { PeersPage } from './pages/PeersPage';
import { ProfilePage } from './pages/ProfilePage';
import { RelaysPage } from './pages/RelaysPage';
import { SecurityLogsPage } from './pages/SecurityLogsPage';
import { SettingsPage } from './pages/SettingsPage';
import type {
  AdminOverviewPayload,
  AuthUser,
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

const TAB_ROUTES: Record<NavTab, string> = {
  overview: '/',
  peers: '/peers',
  relays: '/relays',
  accounts: '/accounts',
  security: '/security',
  settings: '/settings',
  profile: '/profile',
};

function normalizePath(raw: string): string {
  const trimmed = raw.replace(/\/+$/, '');
  return trimmed === '' ? '/' : trimmed;
}

function pathToTab(pathname: string): NavTab {
  switch (normalizePath(pathname)) {
    case '/peers':
      return 'peers';
    case '/relays':
      return 'relays';
    case '/accounts':
      return 'accounts';
    case '/security':
      return 'security';
    case '/settings':
      return 'settings';
    case '/profile':
      return 'profile';
    default:
      return 'overview';
  }
}

function isAuthPath(pathname: string): boolean {
  const norm = normalizePath(pathname);
  return norm === '/login' || norm === '/setup';
}

const ADMIN_NAV_META: Record<NavTab, { label: string; subtitle: string }> = {
  overview: {
    label: '运行总览',
    subtitle: '实时遥测、打洞成功率、成员接入与中继吞吐状态',
  },
  peers: {
    label: '在线设备',
    subtitle: '管理全部已注册 Nyan-Desk 客户端、成员归属与 NAT 拓扑',
  },
  relays: {
    label: '中继与配对',
    subtitle: '实时监控活跃全双工转发通道与待配对房间',
  },
  accounts: {
    label: '账号管理',
    subtitle: '管理普通成员账号的创建、启停、密码重置与在线设备',
  },
  security: {
    label: '安全与日志',
    subtitle: '结构化审计事件流与动态封禁名单 (ACL)',
  },
  settings: {
    label: '参数热配置',
    subtitle: '在线调整并发上限、带宽限速、设备 TTL 与打洞参数（自动同步 TOML）',
  },
  profile: {
    label: '个人账号',
    subtitle: '查看管理员角色权限、修改昵称与登录密码',
  },
};

const MEMBER_NAV_META: Record<NavTab, { label: string; subtitle: string }> = {
  overview: {
    label: '我的工作台',
    subtitle: '查看我名下的在线设备、中继状态与服务接入信息',
  },
  peers: {
    label: '我的设备',
    subtitle: '管理我账号名下当前在线的 Nyan-Desk 客户端设备',
  },
  relays: {
    label: '我的中继',
    subtitle: '实时查看与我相关的活跃中继会话与待配对房间',
  },
  accounts: {
    label: '账号管理',
    subtitle: '仅管理员可用',
  },
  security: {
    label: '安全与日志',
    subtitle: '仅管理员可用',
  },
  settings: {
    label: '参数热配置',
    subtitle: '仅管理员可用',
  },
  profile: {
    label: '个人账号',
    subtitle: '普通成员账号资料、权限说明与密码修改',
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
  const initialPath = normalizePath(window.location.pathname);
  const [pathname, setPathname] = useState<string>(initialPath);
  const [tab, setTab] = useState<NavTab>(() => pathToTab(initialPath));
  const redirectPathRef = useRef<string>(isAuthPath(initialPath) ? '/' : initialPath);

  const [mode, setMode] = useState<ColorMode>(readInitialMode);
  const [seed, setSeed] = useState<ThemeSeed>(readInitialSeed);
  const [paletteOpen, setPaletteOpen] = useState(false);

  const [authChecked, setAuthChecked] = useState(false);
  const [authRequired, setAuthRequired] = useState(false);
  const [setupRequired, setSetupRequired] = useState(false);
  const [legacyTokenEnabled, setLegacyTokenEnabled] = useState(false);
  const [serverVersion, setServerVersion] = useState<string | undefined>(undefined);
  const [authenticated, setAuthenticated] = useState(false);
  const [currentUser, setCurrentUser] = useState<AuthUser | null>(null);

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

  const navigatePath = useCallback((nextRaw: string, replace = false) => {
    const next = normalizePath(nextRaw);
    if (normalizePath(window.location.pathname) !== next) {
      if (replace) {
        window.history.replaceState(null, '', next);
      } else {
        window.history.pushState(null, '', next);
      }
    }
    setPathname(next);
    if (!isAuthPath(next)) {
      setTab(pathToTab(next));
    }
  }, []);

  const navigateTab = useCallback(
    (nextTab: NavTab) => {
      setTab(nextTab);
      navigatePath(TAB_ROUTES[nextTab], false);
    },
    [navigatePath],
  );

  useEffect(() => {
    const onPopState = () => {
      const next = normalizePath(window.location.pathname);
      setPathname(next);
      if (!isAuthPath(next)) {
        setTab(pathToTab(next));
      }
    };
    window.addEventListener('popstate', onPopState);
    return () => window.removeEventListener('popstate', onPopState);
  }, []);

  const isAdmin = currentUser?.role !== 'member';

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
      setSetupRequired(status.setup_required);
      setLegacyTokenEnabled(status.legacy_token_enabled);
      setServerVersion(status.version);
      setAuthenticated(status.authenticated);
      setCurrentUser(status.user);
    } catch {
      setAuthRequired(false);
      setSetupRequired(false);
      setAuthenticated(false);
      setCurrentUser(null);
    } finally {
      setAuthChecked(true);
    }
  }, []);

  useEffect(() => {
    void checkAuth();
  }, [checkAuth]);

  const needsSetupPage =
    authChecked && setupRequired && (!authenticated || currentUser?.auth_mode === 'local_open');
  const needsLoginPage = authChecked && authRequired && !authenticated;
  const showLoginPage = needsSetupPage || needsLoginPage;

  // Synchronize URL between standalone /login|/setup pages and console routes
  useEffect(() => {
    if (!authChecked) return;
    if (needsSetupPage) {
      if (!isAuthPath(pathname)) {
        redirectPathRef.current = pathname;
      }
      if (pathname !== '/setup') {
        navigatePath('/setup', true);
      }
      return;
    }
    if (needsLoginPage) {
      if (!isAuthPath(pathname)) {
        redirectPathRef.current = pathname;
      }
      if (pathname !== '/login') {
        navigatePath('/login', true);
      }
      return;
    }
    // Authenticated -> leave /login or /setup automatically
    if (isAuthPath(pathname)) {
      const target = isAuthPath(redirectPathRef.current) ? '/' : redirectPathRef.current;
      navigatePath(target, true);
    }
  }, [authChecked, needsSetupPage, needsLoginPage, pathname, navigatePath]);

  // Ensure member cannot stay on admin-only tabs
  useEffect(() => {
    if (
      authChecked &&
      !showLoginPage &&
      !isAdmin &&
      (tab === 'accounts' || tab === 'security' || tab === 'settings')
    ) {
      navigatePath('/', true);
    }
  }, [authChecked, showLoginPage, isAdmin, tab, navigatePath]);

  const fetchOverviewOnce = useCallback(
    async (manual = false) => {
      if (manual) setRefreshing(true);
      try {
        const payload = await api.getOverview();
        setOverview(payload);
        setLastUpdatedMs(Date.now());
        if (manual) notify('已同步最新服务端快照');
      } catch (err) {
        if (err instanceof UnauthorizedError) {
          setStoredToken('');
          setAuthenticated(false);
          setAuthRequired(true);
          setCurrentUser(null);
          setOverview(null);
        } else if (manual) {
          notify(err instanceof Error ? err.message : '拉取状态失败');
        }
      } finally {
        if (manual) setRefreshing(false);
      }
    },
    [notify],
  );

  // Subscribe to SSE stream when authenticated and inside console
  useEffect(() => {
    if (!authChecked || !authenticated || showLoginPage) return;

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

    es.addEventListener('auth_expired', () => {
      if (closed) return;
      setStoredToken('');
      setAuthenticated(false);
      setAuthRequired(true);
      setCurrentUser(null);
      setOverview(null);
      notify('当前账号会话已失效或被停用，请重新登录');
      es.close();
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
  }, [authChecked, authenticated, showLoginPage, fetchOverviewOnce, notify]);

  const enterAfterAuth = (user: AuthUser) => {
    const rawTarget = redirectPathRef.current;
    const candidateTab = pathToTab(rawTarget);
    const isAdminUser = user.role !== 'member';
    const targetTab: NavTab =
      !isAdminUser &&
      (candidateTab === 'accounts' || candidateTab === 'security' || candidateTab === 'settings')
        ? 'overview'
        : candidateTab;
    redirectPathRef.current = '/';
    navigatePath(TAB_ROUTES[targetTab], true);
  };

  const handleSetupAdmin = async (username: string, displayName: string, password: string) => {
    const res = await api.setupAdmin(username, displayName, password);
    setSetupRequired(false);
    setAuthRequired(true);
    setAuthenticated(true);
    setCurrentUser(res.user);
    enterAfterAuth(res.user);
    notify(res.message);
  };

  const handleLoginPassword = async (username: string, password: string) => {
    const res = await api.loginWithPassword(username, password);
    setAuthRequired(true);
    setAuthenticated(true);
    setCurrentUser(res.user);
    enterAfterAuth(res.user);
    notify(res.message);
  };

  const handleLoginToken = async (token: string) => {
    const res = await api.loginWithToken(token);
    setAuthRequired(true);
    setAuthenticated(true);
    setCurrentUser(res.user);
    enterAfterAuth(res.user);
    notify(res.message);
  };

  const handleLogout = async () => {
    await api.logout();
    redirectPathRef.current = '/';
    setAuthenticated(false);
    setCurrentUser(null);
    setOverview(null);
    setTab('overview');
    notify('已安全退出登录');
    await checkAuth();
  };

  const navItems = useMemo(() => {
    const items: {
      id: NavTab;
      label: string;
      icon: typeof LayoutDashboard;
      badge?: number;
    }[] = isAdmin
      ? [
          { id: 'overview', label: '运行总览', icon: LayoutDashboard },
          { id: 'peers', label: '在线设备', icon: Laptop, badge: overview?.stats.online_peers },
          {
            id: 'relays',
            label: '中继与配对',
            icon: Network,
            badge: overview?.stats.active_relay_sessions,
          },
          {
            id: 'accounts',
            label: '账号管理',
            icon: Users,
            badge: overview?.accounts_summary?.member_total,
          },
          { id: 'security', label: '安全与日志', icon: Shield },
          { id: 'settings', label: '参数热配置', icon: Sliders },
          { id: 'profile', label: '个人账号', icon: UserCircle },
        ]
      : [
          { id: 'overview', label: '我的工作台', icon: LayoutDashboard },
          { id: 'peers', label: '我的设备', icon: Laptop, badge: overview?.stats.online_peers },
          {
            id: 'relays',
            label: '我的中继',
            icon: Network,
            badge: overview?.stats.active_relay_sessions,
          },
          { id: 'profile', label: '个人账号', icon: UserCircle },
        ];
    return items;
  }, [isAdmin, overview]);

  const navMeta = isAdmin ? ADMIN_NAV_META : MEMBER_NAV_META;

  // 1. Initial authentication check splash (prevents shell flash before /login)
  if (!authChecked) {
    return (
      <div className="m3-auth-loading">
        <img
          src="/nyan-service-logo.png"
          alt="Nyan-Desk Service"
          width={64}
          height={64}
          style={{
            objectFit: 'contain',
            filter: 'drop-shadow(0 4px 10px rgba(15, 23, 42, 0.16))',
          }}
        />
        <div style={{ fontWeight: 600 }}>正在检查 Nyan-Desk-Service 认证状态…</div>
      </div>
    );
  }

  // 2. Dedicated full-screen Login / First-time Admin Setup Page
  if (showLoginPage) {
    return (
      <>
        <LoginPage
          setupRequired={needsSetupPage}
          legacyTokenEnabled={legacyTokenEnabled}
          serverVersion={serverVersion}
          mode={mode}
          seed={seed}
          onToggleMode={() => setMode((m) => (m === 'light' ? 'dark' : 'light'))}
          onSelectSeed={setSeed}
          onSetupAdmin={handleSetupAdmin}
          onLoginPassword={handleLoginPassword}
          onLoginToken={handleLoginToken}
        />
        {snack && (
          <div className="m3-snackbar" role="status" aria-live="polite">
            {snack}
          </div>
        )}
      </>
    );
  }

  // 3. Authenticated Management Console Shell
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
              {overview
                ? `v${overview.server.version} · ${isAdmin ? '管理员控制台' : '成员工作台'}`
                : 'Material 3 控制台'}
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
                onClick={() => navigateTab(item.id)}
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
            <h1>{navMeta[tab].label}</h1>
            <span className="m3-topbar-subtitle">{navMeta[tab].subtitle}</span>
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

            {/* Signed-in Identity Pill */}
            {currentUser && (
              <button
                type="button"
                className={`m3-pill ${isAdmin ? 'primary' : 'success'}`}
                style={{ border: 'none', cursor: 'pointer' }}
                onClick={() => navigateTab('profile')}
                title="点击查看个人账号与修改密码"
              >
                <UserCircle size={14} />
                <span>
                  {isAdmin ? '管理员' : '成员'} · {currentUser.display_name || currentUser.username}
                </span>
              </button>
            )}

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
            <div className="m3-popover-anchor" onClick={(e) => e.stopPropagation()}>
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

            {/* Sign Out */}
            {authenticated && (
              <button
                type="button"
                className="m3-icon-btn"
                onClick={() => void handleLogout()}
                title="退出登录"
                aria-label="退出登录"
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
                  style={{
                    objectFit: 'contain',
                    filter: 'drop-shadow(0 4px 10px rgba(15, 23, 42, 0.16))',
                  }}
                />
                <div style={{ fontWeight: 600 }}>正在连接 Nyan-Desk-Service 遥测接口…</div>
              </div>
            </div>
          ) : (
            <>
              {tab === 'overview' && (
                <OverviewPage data={overview} user={currentUser} onNavigate={navigateTab} />
              )}
              {tab === 'peers' && (
                <PeersPage
                  peers={overview.peers}
                  isAdmin={isAdmin}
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
              {tab === 'accounts' && isAdmin && (
                <AccountsPage
                  onNotify={notify}
                  onRefreshOverview={() => void fetchOverviewOnce(false)}
                />
              )}
              {tab === 'security' && isAdmin && (
                <SecurityLogsPage
                  events={overview.recent_events}
                  blockedDevices={overview.blocked_devices}
                  blockedIps={overview.blocked_ips}
                  onRefresh={() => void fetchOverviewOnce(false)}
                  onNotify={notify}
                />
              )}
              {tab === 'settings' && isAdmin && (
                <SettingsPage
                  onSaved={() => void fetchOverviewOnce(false)}
                  onNotify={notify}
                />
              )}
              {tab === 'profile' && currentUser && (
                <ProfilePage
                  user={currentUser}
                  onUserUpdated={(u) => {
                    setCurrentUser(u);
                    void fetchOverviewOnce(false);
                  }}
                  onNotify={notify}
                />
              )}
            </>
          )}
        </main>
      </div>

      {/* Mobile Bottom M3 Navigation Bar */}
      <nav className="m3-mobile-nav" aria-label="移动端底部导航">
        {navItems.slice(0, 5).map((item) => {
          const Icon = item.icon;
          const active = tab === item.id;
          return (
            <button
              key={item.id}
              type="button"
              className={`m3-mobile-nav-btn ${active ? 'active' : ''}`}
              onClick={() => navigateTab(item.id)}
            >
              <span className="m3-mobile-nav-pill">
                <Icon size={20} />
              </span>
              <span>{item.label}</span>
            </button>
          );
        })}
      </nav>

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
