import { useMemo, useState } from 'react';
import {
  Ban,
  Check,
  Copy,
  Laptop,
  LogOut,
  Search,
  ShieldBan,
  User,
  Wifi,
} from 'lucide-react';
import { api } from '../api';
import { ConfirmDialog } from '../components/M3Dialog';
import type { PeerSummary } from '../types';
import { formatDeviceId, formatDuration, natMeta } from '../utils/format';

interface PeersPageProps {
  peers: PeerSummary[];
  isAdmin: boolean;
  onRefresh: () => void;
  onNotify: (msg: string) => void;
}

type PeerFilter = 'all' | 'host' | 'cone' | 'symmetric';

interface PendingAction {
  kind: 'kick' | 'block_device' | 'block_ip';
  peer: PeerSummary;
}

export function PeersPage({ peers, isAdmin, onRefresh, onNotify }: PeersPageProps) {
  const [query, setQuery] = useState('');
  const [filter, setFilter] = useState<PeerFilter>('all');
  const [copiedId, setCopiedId] = useState<string | null>(null);
  const [pending, setPending] = useState<PendingAction | null>(null);
  const [busy, setBusy] = useState(false);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase().replace(/\s+/g, '');
    return peers.filter((p) => {
      if (filter === 'host' && !p.host_enabled) return false;
      if (filter === 'cone' && p.nat_type !== 'open_or_cone') return false;
      if (filter === 'symmetric' && p.nat_type !== 'symmetric') return false;
      if (!q) return true;
      return (
        p.device_id.toLowerCase().includes(q) ||
        p.host_name.toLowerCase().includes(q) ||
        p.observed_ip.toLowerCase().includes(q) ||
        (p.owner_username ?? '').toLowerCase().includes(q) ||
        (p.owner_display_name ?? '').toLowerCase().includes(q) ||
        (p.public_udp_addr ?? '').toLowerCase().includes(q) ||
        p.local_ips.some((ip) => ip.toLowerCase().includes(q))
      );
    });
  }, [peers, query, filter]);

  const copyId = async (id: string) => {
    try {
      await navigator.clipboard.writeText(id);
      setCopiedId(id);
      onNotify(`已复制设备码 ${formatDeviceId(id)}`);
      window.setTimeout(() => setCopiedId((prev) => (prev === id ? null : prev)), 1600);
    } catch {
      onNotify('复制失败，请手动选中设备码');
    }
  };

  const executeAction = async () => {
    if (!pending) return;
    setBusy(true);
    try {
      if (pending.kind === 'kick') {
        const res = await api.kickPeer(pending.peer.device_id);
        onNotify(res.message);
      } else if (pending.kind === 'block_device') {
        const res = await api.blockTarget('device', pending.peer.device_id);
        onNotify(res.message);
      } else {
        const res = await api.blockTarget('ip', pending.peer.observed_ip);
        onNotify(res.message);
      }
      setPending(null);
      onRefresh();
    } catch (err) {
      onNotify(err instanceof Error ? err.message : '操作失败');
    } finally {
      setBusy(false);
    }
  };

  const dialogMeta = useMemo(() => {
    if (!pending) return { title: '', desc: '', confirmLabel: '' };
    const label = `${pending.peer.host_name} (${formatDeviceId(pending.peer.device_id)})`;
    if (pending.kind === 'kick') {
      return {
        title: '强制断开在线设备？',
        desc: `将立即关闭 ${label} 的信令通道并将其移出在线列表。若客户端开启自动重连，稍后可能重新上线。`,
        confirmLabel: '踢出下线',
      };
    }
    if (pending.kind === 'block_device') {
      return {
        title: '封禁该设备码？',
        desc: `将把设备码 ${formatDeviceId(pending.peer.device_id)} 加入黑名单并立即断开其连接。封禁期间该设备无法再次注册，可随时在「安全与日志」中解封。`,
        confirmLabel: '封禁设备',
      };
    }
    return {
      title: '封禁该公网 IP？',
      desc: `将把 IP ${pending.peer.observed_ip} 加入黑名单并踢出该 IP 下所有已连接设备。可随时在「安全与日志」中解封。`,
      confirmLabel: '封禁 IP',
    };
  }, [pending]);

  return (
    <>
      {/* Search & Filter Toolbar */}
      <div className="m3-card" style={{ display: 'flex', flexDirection: 'column', gap: 14 }}>
        <div style={{ display: 'flex', flexWrap: 'wrap', gap: 12, alignItems: 'center' }}>
          <div className="m3-searchbar">
            <Search size={18} color="var(--md-sys-color-on-surface-variant)" />
            <input
              type="text"
              placeholder="搜索 9 位设备码、主机名、公网 IP 或内网地址…"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              aria-label="搜索在线设备"
            />
          </div>

          <div className="m3-chip-row" role="group" aria-label="设备筛选">
            {(
              [
                ['all', `全部 (${peers.length})`],
                ['host', `可被控 (${peers.filter((p) => p.host_enabled).length})`],
                ['cone', `Cone NAT (${peers.filter((p) => p.nat_type === 'open_or_cone').length})`],
                [
                  'symmetric',
                  `Symmetric (${peers.filter((p) => p.nat_type === 'symmetric').length})`,
                ],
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
        </div>
      </div>

      {/* Peers Data Table */}
      <div className="m3-card" style={{ padding: 0, overflow: 'hidden' }}>
        {filtered.length === 0 ? (
          <div className="m3-empty">
            <div className="m3-empty-icon">
              <Laptop size={26} />
            </div>
            <div style={{ fontWeight: 600, fontSize: 15, color: 'var(--md-sys-color-on-surface)' }}>
              {peers.length === 0
                ? isAdmin
                  ? '当前没有在线注册设备'
                  : '您名下暂无在线设备'
                : '没有匹配筛选条件的设备'}
            </div>
            <div style={{ fontSize: 13 }}>
              {peers.length === 0
                ? isAdmin
                  ? '当 Nyan-Desk 客户端连接到信令端口完成注册后，将自动实时出现在这里。'
                  : '在 Nyan-Desk 客户端配置中继服务并使用您的普通成员账号登录后，设备将自动显示在此。'
                : '请尝试清空关键词或切换 NAT 类型筛选。'}
            </div>
          </div>
        ) : (
          <div className="m3-table-wrap">
            <table className="m3-table">
              <thead>
                <tr>
                  <th>设备码 & 主机名</th>
                  {isAdmin && <th>所属成员</th>}
                  <th>模式</th>
                  <th>NAT 探测</th>
                  <th>公网观测 / UDP 反射</th>
                  <th>内网地址</th>
                  <th>在线与心跳</th>
                  <th style={{ textAlign: 'right' }}>治理操作</th>
                </tr>
              </thead>
              <tbody>
                {filtered.map((p) => {
                  const nat = natMeta(p.nat_type);
                  const onlineSecs = Math.max(0, Math.floor((Date.now() - p.connected_at_ms) / 1000));
                  return (
                    <tr key={p.device_id}>
                      <td>
                        <div style={{ display: 'flex', flexDirection: 'column', gap: 4 }}>
                          <button
                            type="button"
                            onClick={() => copyId(p.device_id)}
                            style={{
                              border: 'none',
                              background: 'transparent',
                              padding: 0,
                              cursor: 'pointer',
                              display: 'inline-flex',
                              alignItems: 'center',
                              gap: 6,
                              color: 'var(--md-sys-color-primary)',
                              fontWeight: 700,
                              fontSize: 14.5,
                              width: 'fit-content',
                            }}
                            title="点击复制设备码"
                          >
                            <span className="mono">{formatDeviceId(p.device_id)}</span>
                            {copiedId === p.device_id ? <Check size={13} /> : <Copy size={13} />}
                          </button>
                          <span style={{ fontSize: 12.5, color: 'var(--md-sys-color-on-surface-variant)' }}>
                            {p.host_name || '未命名主机'}
                          </span>
                        </div>
                      </td>

                      {isAdmin && (
                        <td>
                          {p.owner_username ? (
                            <div style={{ display: 'flex', flexDirection: 'column', gap: 2 }}>
                              <span className="m3-pill success" style={{ width: 'fit-content', height: 24, fontSize: 11.5 }}>
                                <User size={11} />
                                {p.owner_display_name || p.owner_username}
                              </span>
                              <span className="mono" style={{ fontSize: 11.5, color: 'var(--md-sys-color-on-surface-variant)' }}>
                                @{p.owner_username}
                              </span>
                            </div>
                          ) : (
                            <span style={{ fontSize: 12, color: 'var(--md-sys-color-on-surface-variant)' }}>
                              未登录（匿名）
                            </span>
                          )}
                        </td>
                      )}

                      <td>
                        <span className={`m3-pill ${p.host_enabled ? 'primary' : ''}`}>
                          {p.host_enabled ? '可被控 Host' : '仅主控端'}
                        </span>
                      </td>

                      <td>
                        <span
                          className={`m3-pill ${
                            nat.tone === 'success'
                              ? 'success'
                              : nat.tone === 'warning'
                                ? 'warning'
                                : ''
                          }`}
                          title={nat.hint}
                        >
                          {nat.label}
                        </span>
                      </td>

                      <td>
                        <div className="mono" style={{ fontSize: 13 }}>
                          {p.observed_ip}
                        </div>
                        <div
                          className="mono"
                          style={{
                            fontSize: 11.5,
                            color: 'var(--md-sys-color-on-surface-variant)',
                            marginTop: 2,
                          }}
                        >
                          UDP: {p.public_udp_addr ?? '—'}
                        </div>
                      </td>

                      <td>
                        <div
                          className="mono"
                          style={{
                            fontSize: 12,
                            color: 'var(--md-sys-color-on-surface-variant)',
                            maxWidth: 200,
                          }}
                        >
                          {p.local_ips.length > 0 ? p.local_ips.slice(0, 2).join(', ') : '—'}
                          {p.local_ips.length > 2 ? ` +${p.local_ips.length - 2}` : ''}
                        </div>
                      </td>

                      <td>
                        <div style={{ display: 'flex', alignItems: 'center', gap: 6, fontSize: 12.5 }}>
                          <Wifi
                            size={13}
                            color={
                              p.last_seen_ago_secs <= 30
                                ? 'var(--md-sys-color-success)'
                                : 'var(--md-sys-color-warning)'
                            }
                          />
                          <span className="tabular">{p.last_seen_ago_secs}s 前心跳</span>
                        </div>
                        <div
                          style={{
                            fontSize: 11.5,
                            color: 'var(--md-sys-color-on-surface-variant)',
                            marginTop: 2,
                          }}
                        >
                          已在线 {formatDuration(onlineSecs)}
                        </div>
                      </td>

                      <td>
                        <div style={{ display: 'flex', justifyContent: 'flex-end', gap: 6 }}>
                          <button
                            type="button"
                            className="m3-btn m3-btn-tonal m3-btn-sm"
                            onClick={() => setPending({ kind: 'kick', peer: p })}
                            title="踢出在线连接"
                          >
                            <LogOut size={14} />
                            {isAdmin ? '踢出' : '下线'}
                          </button>
                          {isAdmin && (
                            <>
                              <button
                                type="button"
                                className="m3-btn m3-btn-danger-tonal m3-btn-sm"
                                onClick={() => setPending({ kind: 'block_device', peer: p })}
                                title="封禁设备码"
                              >
                                <Ban size={14} />
                                封设备
                              </button>
                              <button
                                type="button"
                                className="m3-icon-btn"
                                style={{ width: 34, height: 34 }}
                                onClick={() => setPending({ kind: 'block_ip', peer: p })}
                                title={`封禁 IP ${p.observed_ip}`}
                              >
                                <ShieldBan size={15} />
                              </button>
                            </>
                          )}
                        </div>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        )}
      </div>

      <ConfirmDialog
        open={pending !== null}
        title={dialogMeta.title}
        description={dialogMeta.desc}
        confirmLabel={dialogMeta.confirmLabel}
        danger
        busy={busy}
        onConfirm={executeAction}
        onCancel={() => setPending(null)}
      />
    </>
  );
}
