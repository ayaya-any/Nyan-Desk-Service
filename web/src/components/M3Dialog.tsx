import { useState, type FormEvent } from 'react';
import { KeyRound, ShieldAlert, ShieldCheck, UserCheck } from 'lucide-react';

interface ConfirmDialogProps {
  open: boolean;
  title: string;
  description: string;
  confirmLabel?: string;
  danger?: boolean;
  busy?: boolean;
  onConfirm: () => void;
  onCancel: () => void;
}

export function ConfirmDialog({
  open,
  title,
  description,
  confirmLabel = '确认执行',
  danger = false,
  busy = false,
  onConfirm,
  onCancel,
}: ConfirmDialogProps) {
  if (!open) return null;

  return (
    <div className="m3-dialog-backdrop" role="dialog" aria-modal="true" onClick={onCancel}>
      <div className="m3-dialog" onClick={(e) => e.stopPropagation()}>
        <div style={{ display: 'flex', alignItems: 'center', gap: 12 }}>
          <div
            className="m3-kpi-icon"
            style={
              danger
                ? {
                    backgroundColor: 'var(--md-sys-color-error-container)',
                    color: 'var(--md-sys-color-on-error-container)',
                  }
                : undefined
            }
          >
            <ShieldAlert size={20} />
          </div>
          <h3 className="m3-dialog-title">{title}</h3>
        </div>
        <p className="m3-dialog-body">{description}</p>
        <div className="m3-dialog-actions">
          <button type="button" className="m3-btn m3-btn-text" onClick={onCancel} disabled={busy}>
            取消
          </button>
          <button
            type="button"
            className={`m3-btn ${danger ? 'm3-btn-danger' : 'm3-btn-filled'}`}
            onClick={onConfirm}
            disabled={busy}
          >
            {busy ? '执行中…' : confirmLabel}
          </button>
        </div>
      </div>
    </div>
  );
}

interface LoginDialogProps {
  setupRequired: boolean;
  legacyTokenEnabled: boolean;
  onSetupAdmin: (username: string, displayName: string, password: string) => Promise<void>;
  onLoginPassword: (username: string, password: string) => Promise<void>;
  onLoginToken: (token: string) => Promise<void>;
}

export function LoginDialog({
  setupRequired,
  legacyTokenEnabled,
  onSetupAdmin,
  onLoginPassword,
  onLoginToken,
}: LoginDialogProps) {
  const [useLegacyToken, setUseLegacyToken] = useState(false);

  // Setup state
  const [setupUsername, setSetupUsername] = useState('admin');
  const [setupDisplayName, setSetupDisplayName] = useState('系统管理员');
  const [setupPassword, setSetupPassword] = useState('');
  const [setupConfirm, setSetupConfirm] = useState('');

  // Login state
  const [username, setUsername] = useState('');
  const [password, setPassword] = useState('');
  const [token, setToken] = useState('');

  const [error, setError] = useState('');
  const [loading, setLoading] = useState(false);

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    setError('');

    if (useLegacyToken) {
      if (!token.trim()) {
        setError('请输入服务端启动时配置的 --admin-token');
        return;
      }
      setLoading(true);
      try {
        await onLoginToken(token.trim());
      } catch (err) {
        setError(err instanceof Error ? err.message : '认证失败');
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
      setError(err instanceof Error ? err.message : '登录失败');
    } finally {
      setLoading(false);
    }
  };

  return (
    <div className="m3-dialog-backdrop" role="dialog" aria-modal="true">
      <form className="m3-dialog" onSubmit={handleSubmit} style={{ maxWidth: 450 }}>
        <div style={{ display: 'flex', alignItems: 'center', gap: 14 }}>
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
            <h2 className="m3-dialog-title">
              {useLegacyToken
                ? '管理令牌验证'
                : setupRequired
                  ? '初始化管理员账号'
                  : '登录 Nyan-Desk 管理后台'}
            </h2>
            <p className="m3-card-desc">
              {useLegacyToken
                ? '使用服务端启动参数配置的传统 Admin Token'
                : setupRequired
                  ? '首次使用账号体系，请先创建系统管理员账号'
                  : '支持管理员与普通成员登录各自权限对应的管理页面'}
            </p>
          </div>
        </div>

        {useLegacyToken ? (
          <div className="m3-field">
            <label htmlFor="admin-token-input">管理令牌（Admin Token）</label>
            <input
              id="admin-token-input"
              type="password"
              className="m3-input mono"
              placeholder="输入 --admin-token 或 NYAN_ADMIN_TOKEN"
              value={token}
              onChange={(e) => setToken(e.target.value)}
              autoFocus
            />
          </div>
        ) : setupRequired ? (
          <>
            <div className="m3-field">
              <label htmlFor="setup-username">管理员用户名</label>
              <input
                id="setup-username"
                type="text"
                className="m3-input mono"
                placeholder="例如：admin（3–32 位字母/数字/._-）"
                value={setupUsername}
                onChange={(e) => setSetupUsername(e.target.value)}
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
              <input
                id="setup-password"
                type="password"
                className="m3-input"
                placeholder="设置管理员登录密码"
                value={setupPassword}
                onChange={(e) => setSetupPassword(e.target.value)}
              />
            </div>
            <div className="m3-field">
              <label htmlFor="setup-confirm">确认密码</label>
              <input
                id="setup-confirm"
                type="password"
                className="m3-input"
                placeholder="再次输入管理员密码"
                value={setupConfirm}
                onChange={(e) => setSetupConfirm(e.target.value)}
              />
            </div>
            <div
              className="m3-card-tonal"
              style={{
                padding: '10px 14px',
                borderRadius: 14,
                fontSize: 12.5,
                color: 'var(--md-sys-color-on-surface-variant)',
                display: 'flex',
                alignItems: 'flex-start',
                gap: 8,
              }}
            >
              <ShieldCheck size={16} style={{ flexShrink: 0, marginTop: 2 }} />
              <span>
                管理员账号专用于登录后台管理页面与管理普通成员，不可用于客户端登录；如需客户端登录，请在初始化后创建普通成员账号。
              </span>
            </div>
          </>
        ) : (
          <>
            <div className="m3-field">
              <label htmlFor="login-username">账号用户名</label>
              <input
                id="login-username"
                type="text"
                className="m3-input mono"
                placeholder="输入管理员或普通成员用户名"
                value={username}
                onChange={(e) => setUsername(e.target.value)}
                autoComplete="username"
                autoFocus
              />
            </div>
            <div className="m3-field">
              <label htmlFor="login-password">登录密码</label>
              <input
                id="login-password"
                type="password"
                className="m3-input"
                placeholder="输入账号密码"
                value={password}
                onChange={(e) => setPassword(e.target.value)}
                autoComplete="current-password"
              />
            </div>
            <div
              className="m3-card-tonal"
              style={{
                padding: '10px 14px',
                borderRadius: 14,
                fontSize: 12.5,
                color: 'var(--md-sys-color-on-surface-variant)',
                display: 'flex',
                alignItems: 'flex-start',
                gap: 8,
              }}
            >
              <UserCheck size={16} style={{ flexShrink: 0, marginTop: 2 }} />
              <span>
                管理员进入完整后台并管理普通成员；普通成员进入个人工作台管理名下设备（同时可登录桌面/移动客户端）。
              </span>
            </div>
          </>
        )}

        {error && (
          <div
            style={{
              fontSize: 12.5,
              color: 'var(--md-sys-color-error)',
              fontWeight: 500,
              padding: '8px 12px',
              borderRadius: 12,
              backgroundColor: 'var(--md-sys-color-error-container)',
            }}
          >
            {error}
          </div>
        )}

        <div className="m3-dialog-actions" style={{ flexDirection: 'column', gap: 8 }}>
          <button
            type="submit"
            className="m3-btn m3-btn-filled"
            disabled={loading}
            style={{ width: '100%' }}
          >
            {loading
              ? '正在处理…'
              : useLegacyToken
                ? '验证令牌并进入'
                : setupRequired
                  ? '创建管理员并进入控制台'
                  : '登录控制台'}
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
      </form>
    </div>
  );
}
