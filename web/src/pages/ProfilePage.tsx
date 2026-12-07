import { useEffect, useState, type FormEvent } from 'react';
import { KeyRound, Save, Shield, User, UserCheck } from 'lucide-react';
import { api } from '../api';
import type { AuthUser } from '../types';
import { formatDateTime } from '../utils/format';

interface ProfilePageProps {
  user: AuthUser;
  onUserUpdated: (user: AuthUser) => void;
  onNotify: (msg: string) => void;
}

export function ProfilePage({ user, onUserUpdated, onNotify }: ProfilePageProps) {
  const [displayName, setDisplayName] = useState(user.display_name);
  const [currentPassword, setCurrentPassword] = useState('');
  const [newPassword, setNewPassword] = useState('');
  const [confirmPassword, setConfirmPassword] = useState('');
  const [savingProfile, setSavingProfile] = useState(false);
  const [savingPassword, setSavingPassword] = useState(false);

  useEffect(() => {
    setDisplayName(user.display_name);
  }, [user.display_name]);

  const isAccountAuth = user.auth_mode === 'account';
  const isAdmin = user.role === 'admin';

  const handleSaveProfile = async (e: FormEvent) => {
    e.preventDefault();
    setSavingProfile(true);
    try {
      const res = await api.updateMe({ display_name: displayName.trim() });
      onUserUpdated(res.user);
      onNotify(res.message);
    } catch (err) {
      onNotify(err instanceof Error ? err.message : '更新资料失败');
    } finally {
      setSavingProfile(false);
    }
  };

  const handleChangePassword = async (e: FormEvent) => {
    e.preventDefault();
    if (!currentPassword) {
      onNotify('请输入当前密码');
      return;
    }
    if (newPassword.length < 6) {
      onNotify('新密码长度至少为 6 位');
      return;
    }
    if (newPassword !== confirmPassword) {
      onNotify('两次输入的新密码不一致');
      return;
    }
    setSavingPassword(true);
    try {
      const res = await api.updateMe({
        current_password: currentPassword,
        new_password: newPassword,
      });
      onUserUpdated(res.user);
      setCurrentPassword('');
      setNewPassword('');
      setConfirmPassword('');
      onNotify(res.message);
    } catch (err) {
      onNotify(err instanceof Error ? err.message : '修改密码失败');
    } finally {
      setSavingPassword(false);
    }
  };

  return (
    <div style={{ display: 'flex', flexDirection: 'column', gap: 18 }}>
      {/* Account Overview Card */}
      <div className="m3-card">
        <div className="m3-card-header" style={{ flexWrap: 'wrap' }}>
          <div style={{ display: 'flex', alignItems: 'center', gap: 14 }}>
            <div className={`m3-kpi-icon ${isAdmin ? '' : 'success'}`} style={{ width: 48, height: 48 }}>
              {isAdmin ? <Shield size={22} /> : <UserCheck size={22} />}
            </div>
            <div>
              <h2 className="m3-card-title" style={{ fontSize: 18 }}>
                {user.display_name}
                <span className={`m3-pill ${isAdmin ? 'primary' : 'success'}`}>
                  {isAdmin ? '管理员' : '普通成员'}
                </span>
              </h2>
              <p className="m3-card-desc mono">@{user.username}</p>
            </div>
          </div>
        </div>

        <div className="m3-grid-2">
          <div className="m3-card-tonal" style={{ padding: '14px 16px', borderRadius: 16 }}>
            <div style={{ fontSize: 12, color: 'var(--md-sys-color-on-surface-variant)' }}>权限与登录范围</div>
            <div style={{ fontSize: 13.5, fontWeight: 600, marginTop: 4 }}>
              {isAdmin
                ? '仅限登录后台管理页面 · 可管理普通成员、全部在线设备与服务端配置（不可登录客户端）'
                : '可登录桌面/移动客户端（需配置中继服务）与个人管理页面 · 可查看并管理自己名下的设备与中继会话'}
            </div>
          </div>

          <div className="m3-card-tonal" style={{ padding: '14px 16px', borderRadius: 16 }}>
            <div style={{ fontSize: 12, color: 'var(--md-sys-color-on-surface-variant)' }}>账号状态信息</div>
            <div style={{ fontSize: 13, marginTop: 4, display: 'flex', flexDirection: 'column', gap: 4 }}>
              <span>
                创建时间：{user.created_at_ms ? formatDateTime(user.created_at_ms) : '—'}
              </span>
              <span>
                最近登录：{user.last_login_at_ms ? formatDateTime(user.last_login_at_ms) : '当前会话'}
              </span>
            </div>
          </div>
        </div>
      </div>

      {!isAccountAuth ? (
        <div className="m3-card">
          <div style={{ fontSize: 13.5, color: 'var(--md-sys-color-on-surface-variant)' }}>
            当前会话通过传统管理令牌或本地开发免登录方式进入。若需使用完整账号体系与个人密码管理，请在退出后完成管理员账号初始化或使用账号密码登录。
          </div>
        </div>
      ) : (
        <div className="m3-grid-2">
          {/* Edit Display Name */}
          <form className="m3-card" onSubmit={handleSaveProfile} style={{ display: 'flex', flexDirection: 'column', gap: 14 }}>
            <div className="m3-card-header" style={{ marginBottom: 0 }}>
              <div>
                <h3 className="m3-card-title">
                  <User size={18} />
                  基本资料
                </h3>
                <p className="m3-card-desc">更新在控制台与设备归属中展示的昵称</p>
              </div>
            </div>

            <div className="m3-field">
              <label htmlFor="profile-username">登录用户名（不可修改）</label>
              <input
                id="profile-username"
                type="text"
                className="m3-input mono"
                value={user.username}
                disabled
              />
            </div>

            <div className="m3-field">
              <label htmlFor="profile-display-name">显示名称</label>
              <input
                id="profile-display-name"
                type="text"
                className="m3-input"
                value={displayName}
                onChange={(e) => setDisplayName(e.target.value)}
                placeholder="输入显示名称"
              />
            </div>

            <div style={{ display: 'flex', justifyContent: 'flex-end', marginTop: 'auto' }}>
              <button
                type="submit"
                className="m3-btn m3-btn-filled"
                disabled={savingProfile || displayName.trim() === user.display_name}
              >
                <Save size={15} />
                {savingProfile ? '保存中…' : '保存资料'}
              </button>
            </div>
          </form>

          {/* Change Password */}
          <form className="m3-card" onSubmit={handleChangePassword} style={{ display: 'flex', flexDirection: 'column', gap: 14 }}>
            <div className="m3-card-header" style={{ marginBottom: 0 }}>
              <div>
                <h3 className="m3-card-title">
                  <KeyRound size={18} />
                  修改登录密码
                </h3>
                <p className="m3-card-desc">修改成功后，其他浏览器与客户端登录态将自动失效</p>
              </div>
            </div>

            <div className="m3-field">
              <label htmlFor="profile-cur-pass">当前密码</label>
              <input
                id="profile-cur-pass"
                type="password"
                className="m3-input"
                value={currentPassword}
                onChange={(e) => setCurrentPassword(e.target.value)}
                autoComplete="current-password"
              />
            </div>

            <div className="m3-field">
              <label htmlFor="profile-new-pass">新密码（至少 6 位）</label>
              <input
                id="profile-new-pass"
                type="password"
                className="m3-input"
                value={newPassword}
                onChange={(e) => setNewPassword(e.target.value)}
                autoComplete="new-password"
              />
            </div>

            <div className="m3-field">
              <label htmlFor="profile-confirm-pass">确认新密码</label>
              <input
                id="profile-confirm-pass"
                type="password"
                className="m3-input"
                value={confirmPassword}
                onChange={(e) => setConfirmPassword(e.target.value)}
                autoComplete="new-password"
              />
            </div>

            <div style={{ display: 'flex', justifyContent: 'flex-end' }}>
              <button
                type="submit"
                className="m3-btn m3-btn-filled"
                disabled={savingPassword || !currentPassword || !newPassword}
              >
                <KeyRound size={15} />
                {savingPassword ? '更新中…' : '更新密码'}
              </button>
            </div>
          </form>
        </div>
      )}
    </div>
  );
}
