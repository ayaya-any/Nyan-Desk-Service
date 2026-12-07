import { useEffect, useState, type FormEvent } from 'react';
import {
  ArrowRight,
  Database,
  Eye,
  EyeOff,
  KeyRound,
  Lock,
  Moon,
  Palette,
  ShieldCheck,
  Sun,
  UserCheck,
  Users,
} from 'lucide-react';
import type { ColorMode, ThemeSeed } from '../types';

const SEED_OPTIONS: { id: ThemeSeed; name: string; color: string }[] = [
  { id: 'ocean', name: '海洋蓝', color: '#0B57D0' },
  { id: 'violet', name: '霓虹紫', color: '#6750A4' },
  { id: 'emerald', name: '翡翠青', color: '#006A6A' },
  { id: 'rose', name: '珊瑚绯', color: '#9C4146' },
];

interface LoginPageProps {
  setupRequired: boolean;
  legacyTokenEnabled: boolean;
  serverVersion?: string;
  mode: ColorMode;
  seed: ThemeSeed;
  onToggleMode: () => void;
  onSelectSeed: (seed: ThemeSeed) => void;
  onSetupAdmin: (username: string, displayName: string, password: string) => Promise<void>;
  onLoginPassword: (username: string, password: string) => Promise<void>;
  onLoginToken: (token: string) => Promise<void>;
}

export function LoginPage({
  setupRequired,
  legacyTokenEnabled,
  serverVersion,
  mode,
  seed,
  onToggleMode,
  onSelectSeed,
  onSetupAdmin,
  onLoginPassword,
  onLoginToken,
}: LoginPageProps) {
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [useLegacyToken, setUseLegacyToken] = useState(false);

  // Setup state
  const [setupUsername, setSetupUsername] = useState('admin');
  const [setupDisplayName, setSetupDisplayName] = useState('系统管理员');
  const [setupPassword, setSetupPassword] = useState('');
  const [setupConfirm, setSetupConfirm] = useState('');
  const [showSetupPwd, setShowSetupPwd] = useState(false);

  // Login state
  const [username, setUsername] = useState('');
  const [password, setPassword] = useState('');
  const [showPwd, setShowPwd] = useState(false);
  const [token, setToken] = useState('');
  const [showToken, setShowToken] = useState(false);

  const [error, setError] = useState('');
  const [loading, setLoading] = useState(false);

  useEffect(() => {
    if (!paletteOpen) return;
    const handler = () => setPaletteOpen(false);
    window.addEventListener('click', handler);
    return () => window.removeEventListener('click', handler);
  }, [paletteOpen]);

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    setError('');

    if (useLegacyToken) {
      if (!token.trim()) {
        setError('请输入服务端配置的 Admin Token');
        return;
      }
      setLoading(true);
      try {
        await onLoginToken(token.trim());
      } catch (err) {
        setError(err instanceof Error ? err.message : '认证失败，请检查管理令牌');
      } finally {
        setLoading(false);
      }
      return;
    }

    if (setupRequired) {
      if (setupUsername.trim().length < 3) {
        setError('管理员用户名长度至少为 3 位');
        return;
      }
      if (setupPassword.length < 6) {
        setError('管理员密码长度至少为 6 位');
        return;
      }
      if (setupPassword !== setupConfirm) {
        setError('两次输入的密码不一致');
        return;
      }
      setLoading(true);
      try {
        await onSetupAdmin(setupUsername.trim(), setupDisplayName.trim(), setupPassword);
      } catch (err) {
        setError(err instanceof Error ? err.message : '初始化管理员失败');
      } finally {
        setLoading(false);
      }
      return;
    }

    if (!username.trim() || !password) {
      setError('请输入用户名和密码');
      return;
    }
    setLoading(true);
    try {
      await onLoginPassword(username.trim(), password);
    } catch (err) {
      setError(err instanceof Error ? err.message : '登录失败，请检查用户名和密码');
    } finally {
      setLoading(false);
    }
  };

  const modeBadgeLabel = useLegacyToken
    ? '传统管理令牌'
    : setupRequired
      ? '首次部署初始化'
      : '账号安全认证';

  const headingTitle = useLegacyToken
    ? '管理令牌验证'
    : setupRequired
      ? '初始化系统管理员'
      : '登录管理控制台';

  const headingDesc = useLegacyToken
    ? '使用 config.toml 或启动参数中设置的 Admin Token 登录管理员后台'
    : setupRequired
      ? '检测到尚未创建管理员账号，请先完成系统管理员初始化设置'
      : '使用管理员或普通成员账号登录，进入对应权限的工作空间';

  return (
    <div className="m3-auth-page">
      {/* Top Floating Bar */}
      <header className="m3-auth-topbar">
        <div className="m3-auth-topbar-brand">
          <img
            src="/nyan-service-logo.png"
            alt="Nyan-Desk Service"
            width={34}
            height={34}
            style={{ objectFit: 'contain' }}
          />
          <span className="m3-auth-topbar-name">Nyan-Desk Service</span>
          {serverVersion && <span className="m3-pill primary">v{serverVersion}</span>}
        </div>

        <div className="m3-auth-topbar-actions">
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
                        onSelectSeed(opt.id);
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

          <button
            type="button"
            className="m3-icon-btn"
            onClick={onToggleMode}
            title={mode === 'light' ? '切换深色模式' : '切换浅色模式'}
            aria-label="切换明暗主题"
          >
            {mode === 'light' ? <Moon size={18} /> : <Sun size={18} />}
          </button>
        </div>
      </header>

      {/* Main Centered Split Auth Container */}
      <main className="m3-auth-main">
        <div className="m3-auth-shell">
          {/* Left Hero / System Overview Panel */}
          <section className="m3-auth-hero" aria-label="系统概览">
            <div className="m3-auth-hero-top">
              <div className="m3-auth-logo-frame">
                <img
                  src="/nyan-service-logo.png"
                  alt="Nyan-Desk Service"
                  width={68}
                  height={68}
                  style={{
                    objectFit: 'contain',
                    filter: 'drop-shadow(0 6px 14px rgba(15, 23, 42, 0.16))',
                  }}
                />
              </div>
              <div>
                <h1 className="m3-auth-hero-title">Nyan-Desk Service</h1>
                <p className="m3-auth-hero-sub">
                  高性能 P2P 打洞信令、加密中继转发与 Material Design 3 统一控制台
                </p>
              </div>
            </div>

            <div className="m3-auth-feature-list">
              <div className="m3-auth-feature-item">
                <div className="m3-auth-feature-icon">
                  <ShieldCheck size={18} />
                </div>
                <div>
                  <div className="m3-auth-feature-title">双角色权限隔离</div>
                  <div className="m3-auth-feature-desc">
                    管理员专用于后台全局管控与成员管理；普通成员可登录个人工作台以及 Windows / Android 客户端。
                  </div>
                </div>
              </div>

              <div className="m3-auth-feature-item">
                <div className="m3-auth-feature-icon tertiary">
                  <Users size={18} />
                </div>
                <div>
                  <div className="m3-auth-feature-title">中继强制成员登录</div>
                  <div className="m3-auth-feature-desc">
                    连接中继服务器必须通过普通成员账号验证，同账号设备自动发现并支持端到端加密直连或中继。
                  </div>
                </div>
              </div>

              <div className="m3-auth-feature-item">
                <div className="m3-auth-feature-icon secondary">
                  <Database size={18} />
                </div>
                <div>
                  <div className="m3-auth-feature-title">TOML 配置与 SQLite 持久化</div>
                  <div className="m3-auth-feature-desc">
                    支持 config.toml 配置与热更新写回，账号、会话、ACL 封禁名单与审计日志全部持久化存储于 SQLite。
                  </div>
                </div>
              </div>
            </div>

            <div className="m3-auth-hero-footer">
              <span className="m3-pill">
                <Lock size={12} />
                PBKDF2-HMAC-SHA256 密码保护
              </span>
              <span className="m3-pill">单二进制零外部依赖</span>
            </div>
          </section>

          {/* Right Form Panel */}
          <section className="m3-auth-form-card" aria-label={headingTitle}>
            <form onSubmit={handleSubmit} className="m3-auth-form">
              <div className="m3-auth-form-header">
                <span className={`m3-pill ${setupRequired ? 'warning' : 'primary'}`}>
                  {setupRequired ? <ShieldCheck size={13} /> : <UserCheck size={13} />}
                  {modeBadgeLabel}
                </span>
                <h2 className="m3-auth-form-title">{headingTitle}</h2>
                <p className="m3-auth-form-desc">{headingDesc}</p>
              </div>

              {useLegacyToken ? (
                <div className="m3-field">
                  <label htmlFor="admin-token-input">管理令牌（Admin Token）</label>
                  <div className="m3-input-wrap">
                    <input
                      id="admin-token-input"
                      type={showToken ? 'text' : 'password'}
                      className="m3-input mono"
                      placeholder="输入 config.toml 或 --admin-token 配置的令牌"
                      value={token}
                      onChange={(e) => setToken(e.target.value)}
                      autoFocus
                    />
                    <button
                      type="button"
                      className="m3-input-eye"
                      onClick={() => setShowToken((v) => !v)}
                      aria-label={showToken ? '隐藏令牌' : '显示令牌'}
                    >
                      {showToken ? <EyeOff size={17} /> : <Eye size={17} />}
                    </button>
                  </div>
                </div>
              ) : setupRequired ? (
                <div className="m3-auth-fields">
                  <div className="m3-field">
                    <label htmlFor="setup-username">管理员用户名</label>
                    <input
                      id="setup-username"
                      type="text"
                      className="m3-input mono"
                      placeholder="例如：admin（3–32 位字母/数字/._-）"
                      value={setupUsername}
                      onChange={(e) => setSetupUsername(e.target.value)}
                      autoComplete="username"
                      autoFocus
                    />
                  </div>
                  <div className="m3-field">
                    <label htmlFor="setup-display-name">显示名称</label>
                    <input
                      id="setup-display-name"
                      type="text"
                      className="m3-input"
                      placeholder="例如：系统管理员"
                      value={setupDisplayName}
                      onChange={(e) => setSetupDisplayName(e.target.value)}
                    />
                  </div>
                  <div className="m3-field">
                    <label htmlFor="setup-password">登录密码（至少 6 位）</label>
                    <div className="m3-input-wrap">
                      <input
                        id="setup-password"
                        type={showSetupPwd ? 'text' : 'password'}
                        className="m3-input"
                        placeholder="设置管理员登录密码"
                        value={setupPassword}
                        onChange={(e) => setSetupPassword(e.target.value)}
                        autoComplete="new-password"
                      />
                      <button
                        type="button"
                        className="m3-input-eye"
                        onClick={() => setShowSetupPwd((v) => !v)}
                        aria-label={showSetupPwd ? '隐藏密码' : '显示密码'}
                      >
                        {showSetupPwd ? <EyeOff size={17} /> : <Eye size={17} />}
                      </button>
                    </div>
                  </div>
                  <div className="m3-field">
                    <label htmlFor="setup-confirm">确认密码</label>
                    <input
                      id="setup-confirm"
                      type={showSetupPwd ? 'text' : 'password'}
                      className="m3-input"
                      placeholder="再次输入管理员密码"
                      value={setupConfirm}
                      onChange={(e) => setSetupConfirm(e.target.value)}
                      autoComplete="new-password"
                    />
                  </div>
                </div>
              ) : (
                <div className="m3-auth-fields">
                  <div className="m3-field">
                    <label htmlFor="login-username">账号用户名</label>
                    <input
                      id="login-username"
                      type="text"
                      className="m3-input mono"
                      placeholder="请输入管理员或普通成员用户名"
                      value={username}
                      onChange={(e) => setUsername(e.target.value)}
                      autoComplete="username"
                      autoFocus
                    />
                  </div>
                  <div className="m3-field">
                    <label htmlFor="login-password">登录密码</label>
                    <div className="m3-input-wrap">
                      <input
                        id="login-password"
                        type={showPwd ? 'text' : 'password'}
                        className="m3-input"
                        placeholder="请输入账号密码"
                        value={password}
                        onChange={(e) => setPassword(e.target.value)}
                        autoComplete="current-password"
                      />
                      <button
                        type="button"
                        className="m3-input-eye"
                        onClick={() => setShowPwd((v) => !v)}
                        aria-label={showPwd ? '隐藏密码' : '显示密码'}
                      >
                        {showPwd ? <EyeOff size={17} /> : <Eye size={17} />}
                      </button>
                    </div>
                  </div>
                </div>
              )}

              {error && (
                <div className="m3-auth-error" role="alert">
                  {error}
                </div>
              )}

              <div className="m3-auth-actions">
                <button
                  type="submit"
                  className="m3-btn m3-btn-filled m3-auth-submit"
                  disabled={loading}
                >
                  <span>
                    {loading
                      ? '正在验证…'
                      : useLegacyToken
                        ? '验证令牌并进入'
                        : setupRequired
                          ? '创建管理员并进入控制台'
                          : '登录控制台'}
                  </span>
                  {!loading && <ArrowRight size={16} />}
                </button>

                {legacyTokenEnabled && (
                  <button
                    type="button"
                    className="m3-btn m3-btn-text m3-btn-sm"
                    style={{ width: '100%' }}
                    onClick={() => {
                      setError('');
                      setUseLegacyToken((v) => !v);
                    }}
                  >
                    <KeyRound size={14} />
                    {useLegacyToken ? '返回账号密码登录' : '使用传统管理令牌 (Admin Token) 登录'}
                  </button>
                )}
              </div>

              <div className="m3-auth-note">
                {setupRequired
                  ? '提示：管理员账号仅用于管理后台与管理普通成员，创建完成后可在「账号管理」中为客户端添加普通成员账号。'
                  : '提示：如果忘记密码，请联系管理员在后台重置；管理员也可通过 config.toml 或 SQLite 数据库进行维护。'}
              </div>
            </form>
          </section>
        </div>
      </main>

      <footer className="m3-auth-footer">
        Nyan-Desk Service · Material Design 3 Console
      </footer>
    </div>
  );
}
