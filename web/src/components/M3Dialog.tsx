import { useState, type FormEvent } from 'react';
import { ShieldAlert } from 'lucide-react';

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
  onLogin: (token: string) => Promise<void>;
}

export function LoginDialog({ onLogin }: LoginDialogProps) {
  const [token, setToken] = useState('');
  const [error, setError] = useState('');
  const [loading, setLoading] = useState(false);

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (!token.trim()) {
      setError('请输入服务端启动时配置的 --admin-token');
      return;
    }
    setLoading(true);
    setError('');
    try {
      await onLogin(token.trim());
    } catch (err) {
      setError(err instanceof Error ? err.message : '认证失败');
    } finally {
      setLoading(false);
    }
  };

  return (
    <div className="m3-dialog-backdrop" role="dialog" aria-modal="true">
      <form className="m3-dialog" onSubmit={handleSubmit}>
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
            <h2 className="m3-dialog-title">管理员身份验证</h2>
            <p className="m3-card-desc">Nyan-Desk Service 已启用管理令牌保护</p>
          </div>
        </div>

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
          {error && (
            <span style={{ fontSize: 12.5, color: 'var(--md-sys-color-error)', fontWeight: 500 }}>
              {error}
            </span>
          )}
        </div>

        <div className="m3-dialog-actions">
          <button type="submit" className="m3-btn m3-btn-filled" disabled={loading} style={{ width: '100%' }}>
            {loading ? '正在验证…' : '进入 Material 3 控制台'}
          </button>
        </div>
      </form>
    </div>
  );
}
