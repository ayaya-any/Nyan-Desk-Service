import { useEffect, useState, type FormEvent } from 'react';
import {
  Database,
  FileText,
  RotateCcw,
  Save,
  ShieldCheck,
  Sliders,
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
      punchMs !== serverCfg.punch_timeout_ms);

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
      };
      const updated = await api.updateConfig(payload);
      setServerCfg(updated);
      setMaxRelays(updated.max_relay_sessions);
      setMaxMbps(updated.relay_max_mbps_per_session);
      setIdleSecs(updated.relay_idle_timeout_secs);
      setPeerTtl(updated.peer_ttl_secs);
      setPunchMs(updated.punch_timeout_ms);
      onNotify(
        updated.persisted_to_config
          ? '服务端运行参数已热更新并同步保存至 TOML 配置文件'
          : '服务端运行参数已热更新并立即生效',
      );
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

      {/* TOML Config & SQLite Database Storage Card */}
      {serverCfg && (
        <div className="m3-card">
          <div className="m3-card-header" style={{ marginBottom: 12 }}>
            <div>
              <h2 className="m3-card-title">
                <Database size={18} />
                TOML 配置文件与 SQLite 数据库
              </h2>
              <p className="m3-card-desc">
                热配置参数会自动写回关联的 TOML 配置文件；账号、会话、ACL 与审计日志均由 SQLite 持久化存储
              </p>
            </div>
            <span className="m3-pill primary">{serverCfg.database_engine}</span>
          </div>

          <div className="m3-grid-2">
            <div className="m3-card-tonal" style={{ padding: '14px 16px', borderRadius: 16 }}>
              <div
                style={{
                  display: 'flex',
                  alignItems: 'center',
                  gap: 6,
                  fontSize: 12.5,
                  fontWeight: 600,
                  color: 'var(--md-sys-color-on-surface-variant)',
                }}
              >
                <FileText size={14} />
                TOML 配置文件路径
              </div>
              <div
                className="mono"
                style={{
                  fontSize: 13,
                  marginTop: 6,
                  wordBreak: 'break-all',
                  color: 'var(--md-sys-color-on-surface)',
                }}
              >
                {serverCfg.config_file_path || '未绑定配置文件（仅使用命令行/默认参数运行）'}
              </div>
            </div>

            <div className="m3-card-tonal" style={{ padding: '14px 16px', borderRadius: 16 }}>
              <div
                style={{
                  display: 'flex',
                  alignItems: 'center',
                  gap: 6,
                  fontSize: 12.5,
                  fontWeight: 600,
                  color: 'var(--md-sys-color-on-surface-variant)',
                }}
              >
                <Database size={14} />
                SQLite 数据库路径
              </div>
              <div
                className="mono"
                style={{
                  fontSize: 13,
                  marginTop: 6,
                  wordBreak: 'break-all',
                  color: 'var(--md-sys-color-on-surface)',
                }}
              >
                {serverCfg.database_path}
              </div>
            </div>
          </div>
        </div>
      )}

      {/* Mandatory Member Auth Info Card */}
      <div className="m3-card">
        <div className="m3-card-header" style={{ marginBottom: 8 }}>
          <div>
            <h2 className="m3-card-title">
              <ShieldCheck size={18} />
              中继接入认证机制
            </h2>
            <p className="m3-card-desc">
              客户端连接本中继服务器已全面采用普通成员账号认证（Access Key 已移除）
            </p>
          </div>
          <span className="m3-pill success">强制成员账号登录</span>
        </div>
        <div
          className="m3-card-tonal"
          style={{
            padding: '12px 16px',
            borderRadius: 16,
            fontSize: 13,
            color: 'var(--md-sys-color-on-surface-variant)',
          }}
        >
          所有接入中继服务器的 Nyan-Desk Windows / Android 客户端均需登录有效的「普通成员」账号。管理员账号仅限登录后台管理页面与管理普通成员，无法用于客户端接入。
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
