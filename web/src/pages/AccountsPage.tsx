import { useCallback, useEffect, useMemo, useState, type FormEvent } from 'react';
import {
  Check,
  Dices,
  KeyRound,
  Laptop,
  Pencil,
  Power,
  Search,
  Shield,
  Trash2,
  UserCheck,
  UserPlus,
  Users,
  UserX,
} from 'lucide-react';
import { api } from '../api';
import { ConfirmDialog } from '../components/M3Dialog';
import type { AccountInfo, AccountsSummary } from '../types';
import { formatDateTime } from '../utils/format';

interface AccountsPageProps {
  onNotify: (msg: string) => void;
  onRefreshOverview: () => void;
}

type StatusFilter = 'all' | 'enabled' | 'disabled';

function randomPassword(len = 12): string {
  const chars = 'ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789!@#$%';
  const bytes = new Uint8Array(len);
  crypto.getRandomValues(bytes);
  return Array.from(bytes, (b) => chars[b % chars.length]).join('');
}

export function AccountsPage({ onNotify, onRefreshOverview }: AccountsPageProps) {
  const [accounts, setAccounts] = useState<AccountInfo[]>([]);
  const [summary, setSummary] = useState<AccountsSummary | null>(null);
  const [loading, setLoading] = useState(true);
  const [query, setQuery] = useState('');
  const [filter, setFilter] = useState<StatusFilter>('all');

  // Create modal
  const [createOpen, setCreateOpen] = useState(false);
  const [newUsername, setNewUsername] = useState('');
  const [newDisplayName, setNewDisplayName] = useState('');
  const [newPassword, setNewPassword] = useState('');
  const [newEnabled, setNewEnabled] = useState(true);
  const [formBusy, setFormBusy] = useState(false);
  const [formError, setFormError] = useState('');

  // Edit / Reset password modal
  const [editTarget, setEditTarget] = useState<AccountInfo | null>(null);
  const [editMode, setEditMode] = useState<'profile' | 'password'>('profile');
  const [editDisplayName, setEditDisplayName] = useState('');
  const [editPassword, setEditPassword] = useState('');

  // Confirm modal (disable / delete)
  const [confirmState, setConfirmState] = useState<{
    kind: 'toggle' | 'delete';
    account: AccountInfo;
  } | null>(null);
  const [confirmBusy, setConfirmBusy] = useState(false);

  const loadAccounts = useCallback(async () => {
    setLoading(true);
    try {
      const res = await api.listAccounts();
      setAccounts(res.accounts);
      setSummary(res.summary);
    } catch (err) {
      onNotify(err instanceof Error ? err.message : '加载账号列表失败');
    } finally {
      setLoading(false);
    }
  }, [onNotify]);

  useEffect(() => {
    void loadAccounts();
  }, [loadAccounts]);

  const membersOnlineDevices = useMemo(
    () =>
      accounts
        .filter((a) => a.role === 'member')
        .reduce((sum, a) => sum + a.online_device_count, 0),
    [accounts],
  );

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    return accounts.filter((a) => {
      if (filter === 'enabled' && !a.enabled) return false;
      if (filter === 'disabled' && a.enabled) return false;
      if (!q) return true;
      return (
        a.username.toLowerCase().includes(q) ||
        a.display_name.toLowerCase().includes(q) ||
        a.role.toLowerCase().includes(q)
      );
    });
  }, [accounts, query, filter]);

  const openCreateModal = () => {
    setNewUsername('');
    setNewDisplayName('');
    setNewPassword('');
    setNewEnabled(true);
    setFormError('');
    setCreateOpen(true);
  };

  const handleCreate = async (e: FormEvent) => {
    e.preventDefault();
    setFormError('');
    if (newUsername.trim().length < 3) {
      setFormError('用户名长度需在 3 到 32 位之间');
      return;
    }
    if (newPassword.length < 6) {
      setFormError('密码长度至少 6 位');
      return;
    }
    setFormBusy(true);
    try {
      const res = await api.createAccount({
        username: newUsername.trim(),
        display_name: newDisplayName.trim() || undefined,
        password: newPassword,
        enabled: newEnabled,
      });
      onNotify(res.message);
      setCreateOpen(false);
      await loadAccounts();
      onRefreshOverview();
    } catch (err) {
      setFormError(err instanceof Error ? err.message : '创建普通成员失败');
    } finally {
      setFormBusy(false);
    }
  };

  const openEditModal = (acc: AccountInfo, mode: 'profile' | 'password') => {
    setEditTarget(acc);
    setEditMode(mode);
    setEditDisplayName(acc.display_name);
    setEditPassword('');
    setFormError('');
  };

  const handleEditSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (!editTarget) return;
    setFormError('');
    if (editMode === 'password' && editPassword.length < 6) {
      setFormError('新密码长度至少 6 位');
      return;
    }
    setFormBusy(true);
    try {
      const res = await api.updateAccount(
        editTarget.id,
        editMode === 'password'
          ? { password: editPassword }
          : { display_name: editDisplayName.trim() },
      );
      onNotify(res.message);
      setEditTarget(null);
      await loadAccounts();
      onRefreshOverview();
    } catch (err) {
      setFormError(err instanceof Error ? err.message : '更新成员账号失败');
    } finally {
      setFormBusy(false);
    }
  };

  const executeConfirm = async () => {
    if (!confirmState) return;
    setConfirmBusy(true);
    try {
      if (confirmState.kind === 'toggle') {
        const nextEnabled = !confirmState.account.enabled;
        const res = await api.updateAccount(confirmState.account.id, { enabled: nextEnabled });
        onNotify(res.message);
      } else {
        const res = await api.deleteAccount(confirmState.account.id);
        onNotify(res.message);
      }
      setConfirmState(null);
      await loadAccounts();
      onRefreshOverview();
    } catch (err) {
      onNotify(err instanceof Error ? err.message : '操作失败');
    } finally {
      setConfirmBusy(false);
    }
  };

  return (
    <>
      {/* Summary KPI Cards */}
      <section className="m3-grid-4" aria-label="账号统计">
        <div className="m3-kpi">
          <div className="m3-kpi-top">
            <span className="m3-kpi-label">普通成员总数</span>
            <div className="m3-kpi-icon">
              <Users size={20} />
            </div>
          </div>
          <div className="m3-kpi-value">{summary?.member_total ?? 0}</div>
          <div className="m3-kpi-sub">
            <span>管理员 {summary?.admin_count ?? 0} 位（仅后台）</span>
          </div>
        </div>

        <div className="m3-kpi">
          <div className="m3-kpi-top">
            <span className="m3-kpi-label">启用中成员</span>
            <div className="m3-kpi-icon success">
              <UserCheck size={20} />
            </div>
          </div>
          <div className="m3-kpi-value">{summary?.member_enabled ?? 0}</div>
          <div className="m3-kpi-sub">
            <span>可登录客户端与个人管理页</span>
          </div>
        </div>

        <div className="m3-kpi">
          <div className="m3-kpi-top">
            <span className="m3-kpi-label">已禁用成员</span>
            <div className="m3-kpi-icon secondary">
              <UserX size={20} />
            </div>
          </div>
          <div className="m3-kpi-value">{summary?.member_disabled ?? 0}</div>
          <div className="m3-kpi-sub">
            <span>禁用后自动踢下线并吊销令牌</span>
          </div>
        </div>

        <div className="m3-kpi">
          <div className="m3-kpi-top">
            <span className="m3-kpi-label">成员在线设备</span>
            <div className="m3-kpi-icon tertiary">
              <Laptop size={20} />
            </div>
          </div>
          <div className="m3-kpi-value">{membersOnlineDevices}</div>
          <div className="m3-kpi-sub">
            <span>已绑定成员身份的活跃终端</span>
          </div>
        </div>
      </section>

      {/* Toolbar */}
      <div className="m3-card" style={{ display: 'flex', flexDirection: 'column', gap: 14 }}>
        <div
          style={{
            display: 'flex',
            flexWrap: 'wrap',
            gap: 12,
            alignItems: 'center',
            justifyContent: 'space-between',
          }}
        >
          <div className="m3-searchbar">
            <Search size={18} color="var(--md-sys-color-on-surface-variant)" />
            <input
              type="text"
              placeholder="搜索用户名、显示名称…"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              aria-label="搜索成员账号"
            />
          </div>

          <div style={{ display: 'flex', flexWrap: 'wrap', gap: 10, alignItems: 'center' }}>
            <div className="m3-chip-row" role="group" aria-label="账号状态筛选">
              {(
                [
                  ['all', `全部 (${accounts.length})`],
                  ['enabled', `启用中 (${accounts.filter((a) => a.enabled).length})`],
                  ['disabled', `已禁用 (${accounts.filter((a) => !a.enabled).length})`],
                ] as const
              ).map(([key, text]) => (
                <button
                  key={key}
                  type="button"
                  className={`m3-chip ${filter === key ? 'selected' : ''}`}
                  onClick={() => setFilter(key)}
                >
                  {filter === key && <Check size={14} />}
                  {text}
                </button>
              ))}
            </div>

            <button type="button" className="m3-btn m3-btn-filled" onClick={openCreateModal}>
              <UserPlus size={16} />
              新建普通成员
            </button>
          </div>
        </div>
      </div>

      {/* Accounts Table */}
      <div className="m3-card" style={{ padding: 0, overflow: 'hidden' }}>
        {loading && accounts.length === 0 ? (
          <div className="m3-empty">正在加载账号列表…</div>
        ) : filtered.length === 0 ? (
          <div className="m3-empty">
            <div className="m3-empty-icon">
              <Users size={26} />
            </div>
            <div style={{ fontWeight: 600, fontSize: 15, color: 'var(--md-sys-color-on-surface)' }}>
              {accounts.length === 0 ? '暂无账号记录' : '没有匹配的账号'}
            </div>
            <div style={{ fontSize: 13 }}>点击右上角「新建普通成员」为客户端用户分配登录账号。</div>
          </div>
        ) : (
          <div className="m3-table-wrap">
            <table className="m3-table">
              <thead>
                <tr>
                  <th>账号 & 显示名称</th>
                  <th>角色与登录范围</th>
                  <th>状态</th>
                  <th>在线设备</th>
                  <th>最近登录 / 创建时间</th>
                  <th style={{ textAlign: 'right' }}>管理操作</th>
                </tr>
              </thead>
              <tbody>
                {filtered.map((acc) => {
                  const isAdminRow = acc.role === 'admin';
                  return (
                    <tr key={acc.id}>
                      <td>
                        <div style={{ display: 'flex', flexDirection: 'column', gap: 3 }}>
                          <span style={{ fontWeight: 700, fontSize: 14.5 }}>{acc.display_name}</span>
                          <span
                            className="mono"
                            style={{ fontSize: 12, color: 'var(--md-sys-color-on-surface-variant)' }}
                          >
                            @{acc.username}
                          </span>
                        </div>
                      </td>

                      <td>
                        <div style={{ display: 'flex', flexDirection: 'column', gap: 4 }}>
                          <span
                            className={`m3-pill ${isAdminRow ? 'primary' : ''}`}
                            style={{ width: 'fit-content' }}
                          >
                            {isAdminRow ? <Shield size={12} /> : <Users size={12} />}
                            {isAdminRow ? '管理员' : '普通成员'}
                          </span>
                          <span
                            style={{ fontSize: 11.5, color: 'var(--md-sys-color-on-surface-variant)' }}
                          >
                            {isAdminRow
                              ? '仅限后台管理页面 · 管理普通成员'
                              : '可登录客户端与个人管理页面'}
                          </span>
                        </div>
                      </td>

                      <td>
                        <span className={`m3-pill ${acc.enabled ? 'success' : 'error'}`}>
                          {acc.enabled ? '启用中' : '已禁用'}
                        </span>
                      </td>

                      <td>
                        <span className="mono" style={{ fontWeight: 600 }}>
                          {isAdminRow ? '—' : `${acc.online_device_count} 台`}
                        </span>
                      </td>

                      <td>
                        <div style={{ fontSize: 12.5 }}>
                          {acc.last_login_at_ms
                            ? `最近登录 ${formatDateTime(acc.last_login_at_ms)}`
                            : '尚未登录'}
                        </div>
                        <div
                          style={{
                            fontSize: 11.5,
                            color: 'var(--md-sys-color-on-surface-variant)',
                            marginTop: 2,
                          }}
                        >
                          创建于 {formatDateTime(acc.created_at_ms)}
                        </div>
                      </td>

                      <td>
                        {isAdminRow ? (
                          <div
                            style={{
                              textAlign: 'right',
                              fontSize: 12,
                              color: 'var(--md-sys-color-on-surface-variant)',
                            }}
                          >
                            系统管理员（保护中）
                          </div>
                        ) : (
                          <div style={{ display: 'flex', justifyContent: 'flex-end', gap: 6 }}>
                            <button
                              type="button"
                              className="m3-btn m3-btn-tonal m3-btn-sm"
                              onClick={() => openEditModal(acc, 'profile')}
                              title="修改显示名称"
                            >
                              <Pencil size={13} />
                              编辑
                            </button>
                            <button
                              type="button"
                              className="m3-btn m3-btn-outlined m3-btn-sm"
                              onClick={() => openEditModal(acc, 'password')}
                              title="重置成员密码"
                            >
                              <KeyRound size={13} />
                              改密
                            </button>
                            <button
                              type="button"
                              className={`m3-btn m3-btn-sm ${
                                acc.enabled ? 'm3-btn-danger-tonal' : 'm3-btn-tonal'
                              }`}
                              onClick={() => setConfirmState({ kind: 'toggle', account: acc })}
                              title={acc.enabled ? '禁用该成员账号' : '重新启用该成员账号'}
                            >
                              <Power size={13} />
                              {acc.enabled ? '禁用' : '启用'}
                            </button>
                            <button
                              type="button"
                              className="m3-icon-btn"
                              style={{ width: 34, height: 34, color: 'var(--md-sys-color-error)' }}
                              onClick={() => setConfirmState({ kind: 'delete', account: acc })}
                              title={`删除成员 ${acc.username}`}
                            >
                              <Trash2 size={15} />
                            </button>
                          </div>
                        )}
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        )}
      </div>

      {/* Create Member Dialog */}
      {createOpen && (
        <div
          className="m3-dialog-backdrop"
          role="dialog"
          aria-modal="true"
          onClick={() => !formBusy && setCreateOpen(false)}
        >
          <form
            className="m3-dialog"
            onClick={(e) => e.stopPropagation()}
            onSubmit={handleCreate}
            style={{ maxWidth: 440 }}
          >
            <h3 className="m3-dialog-title">新建普通成员账号</h3>
            <p className="m3-card-desc">
              普通成员可使用该账号登录 Nyan-Desk 客户端（需配置中继服务）以及个人管理页面。
            </p>

            <div className="m3-field">
              <label htmlFor="new-member-username">用户名（3–32 位英文/数字/._-）</label>
              <input
                id="new-member-username"
                type="text"
                className="m3-input mono"
                placeholder="例如：alice"
                value={newUsername}
                onChange={(e) => setNewUsername(e.target.value)}
                autoFocus
              />
            </div>

            <div className="m3-field">
              <label htmlFor="new-member-display">显示名称（可选）</label>
              <input
                id="new-member-display"
                type="text"
                className="m3-input"
                placeholder="例如：研发部-爱丽丝"
                value={newDisplayName}
                onChange={(e) => setNewDisplayName(e.target.value)}
              />
            </div>

            <div className="m3-field">
              <label htmlFor="new-member-pass">初始登录密码（至少 6 位）</label>
              <div style={{ display: 'flex', gap: 8 }}>
                <input
                  id="new-member-pass"
                  type="text"
                  className="m3-input mono"
                  style={{ flex: 1 }}
                  placeholder="输入初始密码或随机生成"
                  value={newPassword}
                  onChange={(e) => setNewPassword(e.target.value)}
                />
                <button
                  type="button"
                  className="m3-btn m3-btn-tonal m3-btn-sm"
                  onClick={() => setNewPassword(randomPassword(12))}
                >
                  <Dices size={14} />
                  随机
                </button>
              </div>
            </div>

            <label
              style={{
                display: 'flex',
                alignItems: 'center',
                gap: 8,
                fontSize: 13.5,
                cursor: 'pointer',
              }}
            >
              <input
                type="checkbox"
                checked={newEnabled}
                onChange={(e) => setNewEnabled(e.target.checked)}
              />
              <span>创建后立即启用该成员账号</span>
            </label>

            {formError && (
              <div
                style={{
                  fontSize: 12.5,
                  color: 'var(--md-sys-color-error)',
                  padding: '8px 12px',
                  borderRadius: 12,
                  backgroundColor: 'var(--md-sys-color-error-container)',
                }}
              >
                {formError}
              </div>
            )}

            <div className="m3-dialog-actions">
              <button
                type="button"
                className="m3-btn m3-btn-text"
                disabled={formBusy}
                onClick={() => setCreateOpen(false)}
              >
                取消
              </button>
              <button type="submit" className="m3-btn m3-btn-filled" disabled={formBusy}>
                {formBusy ? '创建中…' : '创建成员'}
              </button>
            </div>
          </form>
        </div>
      )}

      {/* Edit / Reset Password Dialog */}
      {editTarget && (
        <div
          className="m3-dialog-backdrop"
          role="dialog"
          aria-modal="true"
          onClick={() => !formBusy && setEditTarget(null)}
        >
          <form
            className="m3-dialog"
            onClick={(e) => e.stopPropagation()}
            onSubmit={handleEditSubmit}
            style={{ maxWidth: 420 }}
          >
            <h3 className="m3-dialog-title">
              {editMode === 'password'
                ? `重置成员密码 · @${editTarget.username}`
                : `编辑成员资料 · @${editTarget.username}`}
            </h3>

            {editMode === 'profile' ? (
              <div className="m3-field">
                <label htmlFor="edit-member-display">显示名称</label>
                <input
                  id="edit-member-display"
                  type="text"
                  className="m3-input"
                  value={editDisplayName}
                  onChange={(e) => setEditDisplayName(e.target.value)}
                  autoFocus
                />
              </div>
            ) : (
              <>
                <p className="m3-card-desc">
                  重置密码后，该成员当前所有的网页与客户端登录状态都将立即失效，并需使用新密码重新登录。
                </p>
                <div className="m3-field">
                  <label htmlFor="edit-member-pass">新密码（至少 6 位）</label>
                  <div style={{ display: 'flex', gap: 8 }}>
                    <input
                      id="edit-member-pass"
                      type="text"
                      className="m3-input mono"
                      style={{ flex: 1 }}
                      placeholder="输入新密码"
                      value={editPassword}
                      onChange={(e) => setEditPassword(e.target.value)}
                      autoFocus
                    />
                    <button
                      type="button"
                      className="m3-btn m3-btn-tonal m3-btn-sm"
                      onClick={() => setEditPassword(randomPassword(12))}
                    >
                      <Dices size={14} />
                      随机
                    </button>
                  </div>
                </div>
              </>
            )}

            {formError && (
              <div
                style={{
                  fontSize: 12.5,
                  color: 'var(--md-sys-color-error)',
                  padding: '8px 12px',
                  borderRadius: 12,
                  backgroundColor: 'var(--md-sys-color-error-container)',
                }}
              >
                {formError}
              </div>
            )}

            <div className="m3-dialog-actions">
              <button
                type="button"
                className="m3-btn m3-btn-text"
                disabled={formBusy}
                onClick={() => setEditTarget(null)}
              >
                取消
              </button>
              <button type="submit" className="m3-btn m3-btn-filled" disabled={formBusy}>
                {formBusy ? '保存中…' : '确认保存'}
              </button>
            </div>
          </form>
        </div>
      )}

      {/* Toggle / Delete Confirmation */}
      <ConfirmDialog
        open={confirmState !== null}
        title={
          confirmState?.kind === 'delete'
            ? `确认删除普通成员 @${confirmState.account.username}？`
            : confirmState?.account.enabled
              ? `确认禁用普通成员 @${confirmState.account.username}？`
              : `重新启用普通成员 @${confirmState?.account.username}？`
        }
        description={
          confirmState?.kind === 'delete'
            ? `删除后将无法恢复，该成员的网页与客户端会话将立即吊销，名下 ${confirmState.account.online_device_count} 台在线设备也会立即断开。`
            : confirmState?.account.enabled
              ? `禁用后该成员将无法登录客户端与管理页面，名下 ${confirmState.account.online_device_count} 台在线设备与中继会话将立即强制断开。`
              : '启用后该成员可恢复登录 Nyan-Desk 客户端与个人管理页面。'
        }
        confirmLabel={
          confirmState?.kind === 'delete'
            ? '确认删除'
            : confirmState?.account.enabled
              ? '确认禁用'
              : '确认启用'
        }
        danger={confirmState?.kind === 'delete' || Boolean(confirmState?.account.enabled)}
        busy={confirmBusy}
        onConfirm={executeConfirm}
        onCancel={() => setConfirmState(null)}
      />
    </>
  );
}
