import { useMemo, useState, type FormEvent } from 'react';
import {
  Ban,
  Check,
  FileText,
  Plus,
  ShieldAlert,
  ShieldCheck,
  Trash2,
} from 'lucide-react';
import { api } from '../api';
import type { AuditEvent } from '../types';
import { eventCategoryLabel, formatDateTime, formatDeviceId } from '../utils/format';

interface SecurityLogsPageProps {
  events: AuditEvent[];
  blockedDevices: string[];
  blockedIps: string[];
  onRefresh: () => void;
  onNotify: (msg: string) => void;
}

type SubTab = 'logs' | 'acl';

export function SecurityLogsPage({
  events,
  blockedDevices,
  blockedIps,
  onRefresh,
  onNotify,
}: SecurityLogsPageProps) {
  const [subTab, setSubTab] = useState<SubTab>('logs');
  const [catFilter, setCatFilter] = useState<string>('all');
  const [aclKind, setAclKind] = useState<'device' | 'ip'>('device');
  const [aclInput, setAclInput] = useState('');
  const [submitting, setSubmitting] = useState(false);

  const filteredEvents = useMemo(() => {
    if (catFilter === 'all') return events;
    return events.filter((e) => e.category === catFilter);
  }, [events, catFilter]);

  const handleAddBlock = async (e: FormEvent) => {
    e.preventDefault();
    const val = aclInput.trim();
    if (!val) return;
    setSubmitting(true);
    try {
      const res = await api.blockTarget(aclKind, val);
      onNotify(res.message);
      setAclInput('');
      onRefresh();
    } catch (err) {
      onNotify(err instanceof Error ? err.message : '添加封禁失败');
    } finally {
      setSubmitting(false);
    }
  };

  const handleUnblock = async (kind: 'device' | 'ip', value: string) => {
    try {
      const res = await api.unblockTarget(kind, value);
      onNotify(res.message);
      onRefresh();
    } catch (err) {
      onNotify(err instanceof Error ? err.message : '解除封禁失败');
    }
  };

  const totalBlocked = blockedDevices.length + blockedIps.length;

  return (
    <>
      <div
        style={{
          display: 'flex',
          flexWrap: 'wrap',
          alignItems: 'center',
          justifyContent: 'space-between',
          gap: 12,
        }}
      >
        <div className="m3-segmented" role="tablist">
          <button
            type="button"
            className={subTab === 'logs' ? 'active' : ''}
            onClick={() => setSubTab('logs')}
          >
            <FileText size={15} />
            实时审计日志 ({events.length})
          </button>
          <button
            type="button"
            className={subTab === 'acl' ? 'active' : ''}
            onClick={() => setSubTab('acl')}
          >
            <Ban size={15} />
            封禁名单 ACL ({totalBlocked})
          </button>
        </div>
      </div>

      {subTab === 'logs' ? (
        <div className="m3-card" style={{ display: 'flex', flexDirection: 'column', gap: 16 }}>
          <div className="m3-chip-row">
            {(['all', 'account', 'peer', 'punch', 'relay', 'security', 'config'] as const).map((cat) => (
              <button
                key={cat}
                type="button"
                className={`m3-chip ${catFilter === cat ? 'selected' : ''}`}
                onClick={() => setCatFilter(cat)}
              >
                {catFilter === cat && <Check size={14} />}
                {cat === 'all' ? '全部事件' : eventCategoryLabel(cat)}
              </button>
            ))}
          </div>

          {filteredEvents.length === 0 ? (
            <div className="m3-empty">
              <div className="m3-empty-icon">
                <FileText size={24} />
              </div>
              <div>暂无匹配分类的审计记录</div>
            </div>
          ) : (
            <div style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
              {filteredEvents.map((ev) => (
                <div
                  key={ev.id}
                  style={{
                    display: 'flex',
                    alignItems: 'center',
                    gap: 12,
                    padding: '11px 14px',
                    borderRadius: 16,
                    backgroundColor: 'var(--md-sys-color-surface-container-low)',
                    flexWrap: 'wrap',
                  }}
                >
                  <span
                    className="mono"
                    style={{
                      fontSize: 12,
                      color: 'var(--md-sys-color-on-surface-variant)',
                      minWidth: 132,
                    }}
                  >
                    {formatDateTime(ev.timestamp_ms)}
                  </span>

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
                    style={{ height: 26, fontSize: 11.5 }}
                  >
                    {eventCategoryLabel(ev.category)}
                  </span>

                  <span style={{ flex: 1, fontSize: 13.5, minWidth: 200 }}>{ev.message}</span>
                </div>
              ))}
            </div>
          )}
        </div>
      ) : (
        <div style={{ display: 'flex', flexDirection: 'column', gap: 18 }}>
          {/* Quick Block Form */}
          <form className="m3-card" onSubmit={handleAddBlock}>
            <div className="m3-card-header">
              <div>
                <h2 className="m3-card-title">
                  <ShieldAlert size={18} />
                  添加动态访问控制封禁规则
                </h2>
                <p className="m3-card-desc">
                  添加后将即时阻断新注册请求，并自动踢出当前命中该设备码或 IP 的在线连接
                </p>
              </div>
            </div>

            <div style={{ display: 'flex', flexWrap: 'wrap', gap: 12, alignItems: 'center' }}>
              <div className="m3-segmented">
                <button
                  type="button"
                  className={aclKind === 'device' ? 'active' : ''}
                  onClick={() => setAclKind('device')}
                >
                  设备码
                </button>
                <button
                  type="button"
                  className={aclKind === 'ip' ? 'active' : ''}
                  onClick={() => setAclKind('ip')}
                >
                  来源 IP
                </button>
              </div>

              <input
                type="text"
                className="m3-input mono"
                style={{ flex: 1, minWidth: 220 }}
                placeholder={
                  aclKind === 'device' ? '例如：123456789 或 123 456 789' : '例如：203.0.113.42'
                }
                value={aclInput}
                onChange={(e) => setAclInput(e.target.value)}
              />

              <button
                type="submit"
                className="m3-btn m3-btn-danger"
                disabled={submitting || !aclInput.trim()}
              >
                <Plus size={16} />
                加入封禁名单
              </button>
            </div>
          </form>

          {/* Lists */}
          <div className="m3-grid-2">
            <div className="m3-card">
              <div className="m3-card-header">
                <h3 className="m3-card-title">已封禁设备码 ({blockedDevices.length})</h3>
              </div>
              {blockedDevices.length === 0 ? (
                <div style={{ display: 'flex', alignItems: 'center', gap: 8, fontSize: 13.5, color: 'var(--md-sys-color-on-surface-variant)' }}>
                  <ShieldCheck size={16} color="var(--md-sys-color-success)" />
                  暂无被封禁的设备码
                </div>
              ) : (
                <div style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
                  {blockedDevices.map((dev) => (
                    <div
                      key={dev}
                      className="m3-card-tonal"
                      style={{
                        padding: '10px 14px',
                        borderRadius: 14,
                        display: 'flex',
                        alignItems: 'center',
                        justifyContent: 'space-between',
                      }}
                    >
                      <span className="mono" style={{ fontWeight: 600 }}>
                        {formatDeviceId(dev)}
                      </span>
                      <button
                        type="button"
                        className="m3-btn m3-btn-text m3-btn-sm"
                        onClick={() => handleUnblock('device', dev)}
                      >
                        <Trash2 size={14} />
                        解封
                      </button>
                    </div>
                  ))}
                </div>
              )}
            </div>

            <div className="m3-card">
              <div className="m3-card-header">
                <h3 className="m3-card-title">已封禁来源 IP ({blockedIps.length})</h3>
              </div>
              {blockedIps.length === 0 ? (
                <div style={{ display: 'flex', alignItems: 'center', gap: 8, fontSize: 13.5, color: 'var(--md-sys-color-on-surface-variant)' }}>
                  <ShieldCheck size={16} color="var(--md-sys-color-success)" />
                  暂无被封禁的 IP 地址
                </div>
              ) : (
                <div style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
                  {blockedIps.map((ip) => (
                    <div
                      key={ip}
                      className="m3-card-tonal"
                      style={{
                        padding: '10px 14px',
                        borderRadius: 14,
                        display: 'flex',
                        alignItems: 'center',
                        justifyContent: 'space-between',
                      }}
                    >
                      <span className="mono" style={{ fontWeight: 600 }}>
                        {ip}
                      </span>
                      <button
                        type="button"
                        className="m3-btn m3-btn-text m3-btn-sm"
                        onClick={() => handleUnblock('ip', ip)}
                      >
                        <Trash2 size={14} />
                        解封
                      </button>
                    </div>
                  ))}
                </div>
              )}
            </div>
          </div>
        </div>
      )}
    </>
  );
}
