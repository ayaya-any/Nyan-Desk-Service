import { useEffect, useState, type FormEvent } from 'react';
import {
  Dices,
  KeyRound,
  RotateCcw,
  Save,
  Sliders,
  Trash2,
  UserCheck,
} from 'lucide-react';
import { api } from '../api';
import type { ConfigResponse, UpdateConfigRequest } from '../types';

interface SettingsPageProps {
  onSaved: () => void;
  onNotify: (msg: string) => void;
}

export function SettingsPage({ onSaved, onNotify }: SettingsPageProps) {
  const [serverCfg, setServerCfg] = useState<ConfigResponse | null>(null);
  const [maxRelays, setMaxRelays] = useState(256);
  const [maxMbps, setMaxMbps] = useState(0);
  const [idleSecs, setIdleSecs] = useState(120);
  const [peerTtl, setPeerTtl] = useState(65);
  const [punchMs, setPunchMs] = useState(3500);
  const [newAccessKey, setNewAccessKey] = useState('');
  const [clearAccessKey, setClearAccessKey] = useState(false);
  const [requireAccountAuth, setRequireAccountAuth] = useState(false);
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);

  const loadConfig = async () => {
    setLoading(true);
    try {
      const cfg = await api.getConfig();
      setServerCfg(cfg);
      setMaxRelays(cfg.max_relay_sessions);
      setMaxMbps(cfg.relay_max_mbps_per_session);
      setIdleSecs(cfg.relay_idle_timeout_secs);
      setPeerTtl(cfg.peer_ttl_secs);
      setPunchMs(cfg.punch_timeout_ms);
      setNewAccessKey('');
      setClearAccessKey(false);
      setRequireAccountAuth(cfg.require_account_auth);
    } catch (err) {
      onNotify(err instanceof Error ? err.message : '加载配置失败');
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    void loadConfig();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const isDirty =
    serverCfg !== null &&
    (maxRelays !== serverCfg.max_relay_sessions ||
      maxMbps !== serverCfg.relay_max_mbps_per_session ||
      idleSecs !== serverCfg.relay_idle_timeout_secs ||
      peerTtl !== serverCfg.peer_ttl_secs ||
      punchMs !== serverCfg.punch_timeout_ms ||
      requireAccountAuth !== serverCfg.require_account_auth ||
      newAccessKey.trim().length > 0 ||
      clearAccessKey);

  const generateKey = () => {
    const bytes = new Uint8Array(18);
    crypto.getRandomValues(bytes);
    const key = Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('');
    setNewAccessKey(key);
    setClearAccessKey(false);
  };

  const handleSave = async (e: FormEvent) => {
    e.preventDefault();
    setSaving(true);
    try {
      const payload: UpdateConfigRequest = {
        max_relay_sessions: Number(maxRelays) || 1,
        relay_max_mbps_per_session: Math.max(0, Number(maxMbps) || 0),
        relay_idle_timeout_secs: Number(idleSecs) || 120,
        peer_ttl_secs: Number(peerTtl) || 65,
        punch_timeout_ms: Number(punchMs) || 3500,
        require_account_auth: requireAccountAuth,
      };
      if (clearAccessKey) {
        payload.access_key = '';
      } else if (newAccessKey.trim()) {
        payload.access_key = newAccessKey.trim();
      }
      const updated = await api.updateConfig(payload);
      setServerCfg(updated);
      setMaxRelays(updated.max_relay_sessions);
      setMaxMbps(updated.relay_max_mbps_per_session);
      setIdleSecs(updated.relay_idle_timeout_secs);
      setPeerTtl(updated.peer_ttl_secs);
      setPunchMs(updated.punch_timeout_ms);
      setRequireAccountAuth(updated.require_account_auth);
      setNewAccessKey('');
      setClearAccessKey(false);
      onNotify('服务端运行参数已热更新并立即生效');
      onSaved();
    } catch (err) {
      onNotify(err instanceof Error ? err.message : '保存配置失败');
    } finally {
      setSaving(false);
    }
  };

  if (loading && !serverCfg) {
    return (
      <div className="m3-card">
        <div className="m3-empty">正在读取服务端运行配置…</div>
      </div>
    );
  }

  return (
    <form onSubmit={handleSave} style={{ display: 'flex', flexDirection: 'column', gap: 18 }}>
      <div className="m3-card">
        <div className="m3-card-header">
          <div>
            <h2 className="m3-card-title">
              <Sliders size={18} />
              转发容量与打洞调优（运行期热生效）
            </h2>
            <p className="m3-card-desc">
              无需重启 Nyan-Desk-Service，保存后对新会话与心跳检测即刻生效
            </p>
          </div>
          {isDirty && <span className="m3-pill warning">存在未保存更改</span>}
        </div>

        <div className="m3-grid-2">
          <div className="m3-field">
            <label htmlFor="cfg-max-relays">最大并发中继会话数</label>
            <input
              id="cfg-max-relays"
              type="number"
              min={1}
              max={10000}
              className="m3-input mono"
              value={maxRelays}
              onChange={(e) => setMaxRelays(Number(e.target.value))}
            />
            <span className="m3-field-hint">范围 1 – 10000，超出上限的新中继连接将被拒绝</span>
          </div>

          <div className="m3-field">
            <label htmlFor="cfg-max-mbps">单会话中继带宽上限（Mbps）</label>
            <input
              id="cfg-max-mbps"
              type="number"
              min={0}
              max={10000}
              className="m3-input mono"
              value={maxMbps}
              onChange={(e) => setMaxMbps(Number(e.target.value))}
            />
            <span className="m3-field-hint">设为 0 表示不限速；采用 100ms 平滑窗口令牌限流</span>
          </div>

          <div className="m3-field">
            <label htmlFor="cfg-idle-secs">中继空闲超时断开（秒）</label>
            <input
              id="cfg-idle-secs"
              type="number"
              min={15}
              max={86400}
              className="m3-input mono"
              value={idleSecs}
              onChange={(e) => setIdleSecs(Number(e.target.value))}
            />
            <span className="m3-field-hint">双向均无数据包传输超过该时长后自动回收中继连接</span>
          </div>

          <div className="m3-field">
            <label htmlFor="cfg-peer-ttl">在线设备心跳过期 TTL（秒）</label>
            <input
              id="cfg-peer-ttl"
              type="number"
              min={15}
              max={600}
              className="m3-input mono"
              value={peerTtl}
              onChange={(e) => setPeerTtl(Number(e.target.value))}
            />
            <span className="m3-field-hint">建议设置为客户端心跳周期（20s）的 3 倍左右</span>
          </div>

          <div className="m3-field">
            <label htmlFor="cfg-punch-ms">UDP P2P 打洞等待窗口（毫秒）</label>
            <input
              id="cfg-punch-ms"
              type="number"
              min={800}
              max={15000}
              step={100}
              className="m3-input mono"
              value={punchMs}
              onChange={(e) => setPunchMs(Number(e.target.value))}
            />
            <span className="m3-field-hint">
              客户端在此超时窗口内未打通 UDP 直连，将自动回落至 TCP 中继转发
            </span>
          </div>
        </div>
      </div>

      {/* Client Account Authentication Policy Card */}
      <div className="m3-card">
        <div className="m3-card-header" style={{ marginBottom: 10 }}>
          <div>
            <h2 className="m3-card-title">
              <UserCheck size={18} />
              客户端普通成员账号认证策略
            </h2>
            <p className="m3-card-desc">
              控制 Nyan-Desk Windows / Android 客户端接入中继服务时是否强制要求登录普通成员账号
            </p>
          </div>
          <span className={`m3-pill ${requireAccountAuth ? 'success' : ''}`}>
            {requireAccountAuth ? '已开启强制登录' : '可选登录（兼容匿名）'}
          </span>
        </div>

        <label
          className="m3-card-tonal"
          style={{
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'space-between',
            gap: 16,
            padding: '14px 16px',
            borderRadius: 16,
            cursor: 'pointer',
          }}
        >
          <div style={{ display: 'flex', flexDirection: 'column', gap: 4 }}>
            <strong style={{ fontSize: 14 }}>强制客户端登录普通成员账号后才能接入中继服务</strong>
            <span style={{ fontSize: 12.5, color: 'var(--md-sys-color-on-surface-variant)' }}>
              开启后，未登录成员账号的匿名客户端将被自动下线且无法注册；管理员账号仅限后台管理页面，始终禁止登录客户端。关闭时仍允许客户端主动登录成员账号以绑定设备归属。
            </span>
          </div>
          <input
            type="checkbox"
            checked={requireAccountAuth}
            onChange={(e) => setRequireAccountAuth(e.target.checked)}
            style={{ width: 20, height: 20, accentColor: 'var(--md-sys-color-primary)', flexShrink: 0 }}
          />
        </label>
      </div>

      {/* Access Key Card */}
      <div className="m3-card">
        <div className="m3-card-header">
          <div>
            <h2 className="m3-card-title">
              <KeyRound size={18} />
              客户端接入密钥（Access Key）
            </h2>
            <p className="m3-card-desc">
              当前状态：
              {clearAccessKey ? (
                <strong style={{ color: 'var(--md-sys-color-warning)' }}>保存后将清空密钥（开放模式）</strong>
              ) : serverCfg?.access_key_set ? (
                <strong className="mono" style={{ color: 'var(--md-sys-color-success)' }}>
                  已启用（{serverCfg.access_key_preview}）
                </strong>
              ) : (
                <span>未设置（允许任意客户端注册）</span>
              )}
            </p>
          </div>
        </div>

        <div style={{ display: 'flex', flexWrap: 'wrap', gap: 10, alignItems: 'center' }}>
          <input
            type="text"
            className="m3-input mono"
            style={{ flex: 1, minWidth: 260 }}
            placeholder="留空则保持当前密钥不变；输入新字符串可立即轮换密钥"
            value={newAccessKey}
            onChange={(e) => {
              setNewAccessKey(e.target.value);
              setClearAccessKey(false);
            }}
          />
          <button type="button" className="m3-btn m3-btn-tonal" onClick={generateKey}>
            <Dices size={16} />
            随机生成
          </button>
          {serverCfg?.access_key_set && (
            <button
              type="button"
              className="m3-btn m3-btn-danger-tonal"
              onClick={() => {
                setNewAccessKey('');
                setClearAccessKey(true);
              }}
            >
              <Trash2 size={16} />
              清空密钥
            </button>
          )}
        </div>
      </div>

      {/* Action Bar */}
      <div style={{ display: 'flex', justifyContent: 'flex-end', gap: 12 }}>
        <button
          type="button"
          className="m3-btn m3-btn-outlined"
          disabled={!isDirty || saving}
          onClick={() => void loadConfig()}
        >
          <RotateCcw size={16} />
          还原
        </button>
        <button
          type="submit"
          className="m3-btn m3-btn-filled"
          disabled={!isDirty || saving}
        >
          <Save size={16} />
          {saving ? '保存中…' : '保存并立即生效'}
        </button>
      </div>
    </form>
  );
}
