import { useState } from 'react';
import {
  ArrowDownUp,
  ArrowRight,
  Clock,
  Hourglass,
  Network,
  Unplug,
} from 'lucide-react';
import { api } from '../api';
import { ConfirmDialog } from '../components/M3Dialog';
import type { ActiveRelaySummary, PendingRoomSummary } from '../types';
import { formatBytes, formatDeviceId, formatDuration } from '../utils/format';

interface RelaysPageProps {
  activeRelays: ActiveRelaySummary[];
  pendingRooms: PendingRoomSummary[];
  maxRelays: number;
  maxMbpsPerSession: number;
  onRefresh: () => void;
  onNotify: (msg: string) => void;
}

export function RelaysPage({
  activeRelays,
  pendingRooms,
  maxRelays,
  maxMbpsPerSession,
  onRefresh,
  onNotify,
}: RelaysPageProps) {
  const [kickTarget, setKickTarget] = useState<ActiveRelaySummary | null>(null);
  const [busy, setBusy] = useState(false);

  const handleKick = async () => {
    if (!kickTarget) return;
    setBusy(true);
    try {
      const res = await api.kickRelay(kickTarget.session_token);
      onNotify(res.message);
      setKickTarget(null);
      onRefresh();
    } catch (err) {
      onNotify(err instanceof Error ? err.message : '断开中继失败');
    } finally {
      setBusy(false);
    }
  };

  return (
    <>
      {/* Active Relay Bridges */}
      <div className="m3-card">
        <div className="m3-card-header" style={{ flexWrap: 'wrap' }}>
          <div>
            <h2 className="m3-card-title">
              <Network size={18} />
              活跃 TCP 中继桥接（{activeRelays.length} / {maxRelays}）
            </h2>
            <p className="m3-card-desc">
              128 KB 高吞吐全双工缓冲区 · 当前单会话平滑限速：
              {maxMbpsPerSession > 0 ? `${maxMbpsPerSession} Mbps` : '不限速'}
            </p>
          </div>
          <span className="m3-pill primary">
            <ArrowDownUp size={13} />
            活跃通道实时追踪
          </span>
        </div>

        {activeRelays.length === 0 ? (
          <div className="m3-empty">
            <div className="m3-empty-icon">
              <Network size={26} />
            </div>
            <div style={{ fontWeight: 600, fontSize: 15, color: 'var(--md-sys-color-on-surface)' }}>
              当前无活跃中继转发会话
            </div>
            <div style={{ fontSize: 13 }}>
              当客户端之间因对称型 NAT 无法完成 P2P UDP 打洞而回落中继时，将在此实时显示双向流量并支持强制断开。
            </div>
          </div>
        ) : (
          <div style={{ display: 'flex', flexDirection: 'column', gap: 14 }}>
            {activeRelays.map((r) => {
              const totalBytes = r.bytes_h2c + r.bytes_c2h;
              return (
                <div
                  key={r.session_token}
                  className="m3-card-tonal"
                  style={{
                    borderRadius: 20,
                    padding: '18px 20px',
                    display: 'flex',
                    flexWrap: 'wrap',
                    alignItems: 'center',
                    justifyContent: 'space-between',
                    gap: 16,
                  }}
                >
                  {/* Endpoints Chain */}
                  <div style={{ display: 'flex', alignItems: 'center', gap: 14, flexWrap: 'wrap' }}>
                    <div>
                      <div style={{ fontSize: 11.5, color: 'var(--md-sys-color-on-surface-variant)' }}>
                        控制端 Client
                      </div>
                      <div style={{ fontWeight: 700, fontSize: 14.5 }}>
                        {r.client_name}
                        {r.client_username && (
                          <span
                            className="mono"
                            style={{
                              fontSize: 11.5,
                              fontWeight: 500,
                              marginLeft: 6,
                              color: 'var(--md-sys-color-primary)',
                            }}
                          >
                            @{r.client_username}
                          </span>
                        )}
                      </div>
                      <div className="mono" style={{ fontSize: 12, color: 'var(--md-sys-color-on-surface-variant)' }}>
                        {formatDeviceId(r.client_device_id)} · {r.client_addr}
                      </div>
                    </div>

                    <div
                      style={{
                        width: 34,
                        height: 34,
                        borderRadius: 9999,
                        backgroundColor: 'var(--md-sys-color-primary-container)',
                        color: 'var(--md-sys-color-on-primary-container)',
                        display: 'grid',
                        placeItems: 'center',
                      }}
                    >
                      <ArrowRight size={16} />
                    </div>

                    <div>
                      <div style={{ fontSize: 11.5, color: 'var(--md-sys-color-on-surface-variant)' }}>
                        被控端 Host
                      </div>
                      <div style={{ fontWeight: 700, fontSize: 14.5 }}>
                        {r.host_name}
                        {r.host_username && (
                          <span
                            className="mono"
                            style={{
                              fontSize: 11.5,
                              fontWeight: 500,
                              marginLeft: 6,
                              color: 'var(--md-sys-color-primary)',
                            }}
                          >
                            @{r.host_username}
                          </span>
                        )}
                      </div>
                      <div className="mono" style={{ fontSize: 12, color: 'var(--md-sys-color-on-surface-variant)' }}>
                        {formatDeviceId(r.host_device_id)} · {r.host_addr}
                      </div>
                    </div>
                  </div>

                  {/* Live Counters & Action */}
                  <div style={{ display: 'flex', alignItems: 'center', gap: 16, flexWrap: 'wrap' }}>
                    <div style={{ textAlign: 'right' }}>
                      <div className="mono" style={{ fontSize: 14, fontWeight: 700 }}>
                        总流量 {formatBytes(totalBytes)}
                      </div>
                      <div
                        className="mono"
                        style={{ fontSize: 12, color: 'var(--md-sys-color-on-surface-variant)' }}
                      >
                        Host→Client {formatBytes(r.bytes_h2c)} · Client→Host {formatBytes(r.bytes_c2h)}
                      </div>
                      <div
                        style={{
                          fontSize: 11.5,
                          color: 'var(--md-sys-color-on-surface-variant)',
                          marginTop: 2,
                          display: 'inline-flex',
                          alignItems: 'center',
                          gap: 6,
                        }}
                      >
                        <Clock size={12} />
                        持续 {formatDuration(r.duration_secs)} · Token{' '}
                        <span className="mono">{r.session_token.slice(0, 8)}</span>
                      </div>
                    </div>

                    <button
                      type="button"
                      className="m3-btn m3-btn-danger-tonal m3-btn-sm"
                      onClick={() => setKickTarget(r)}
                    >
                      <Unplug size={15} />
                      断开转发
                    </button>
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </div>

      {/* Pending Rooms */}
      <div className="m3-card">
        <div className="m3-card-header">
          <div>
            <h2 className="m3-card-title">
              <Hourglass size={18} />
              待配对与打洞协调房间（{pendingRooms.length}）
            </h2>
            <p className="m3-card-desc">
              会话配对房间最长保留 60 秒；P2P 打洞成功或双向中继握手完成后将自动清除
            </p>
          </div>
        </div>

        {pendingRooms.length === 0 ? (
          <div style={{ fontSize: 13.5, color: 'var(--md-sys-color-on-surface-variant)', padding: '8px 0' }}>
            当前没有等待配对的临时会话房间。
          </div>
        ) : (
          <div className="m3-table-wrap">
            <table className="m3-table">
              <thead>
                <tr>
                  <th>Session Token</th>
                  <th>控制端 Client</th>
                  <th>被控端 Host</th>
                  <th>当前阶段</th>
                  <th>等待时长</th>
                </tr>
              </thead>
              <tbody>
                {pendingRooms.map((room) => (
                  <tr key={room.session_token}>
                    <td className="mono">{room.session_token.slice(0, 12)}…</td>
                    <td>
                      {room.client_name}{' '}
                      <span className="mono" style={{ color: 'var(--md-sys-color-on-surface-variant)' }}>
                        ({formatDeviceId(room.client_device_id)})
                      </span>
                    </td>
                    <td>
                      {room.host_name}{' '}
                      <span className="mono" style={{ color: 'var(--md-sys-color-on-surface-variant)' }}>
                        ({formatDeviceId(room.host_device_id)})
                      </span>
                    </td>
                    <td>
                      <span className={`m3-pill ${room.relay_notified ? 'warning' : 'primary'}`}>
                        {room.relay_notified ? '等待中继双端握手' : 'P2P 打洞协调中'}
                      </span>
                    </td>
                    <td className="mono">{room.age_secs}s</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </div>

      <ConfirmDialog
        open={kickTarget !== null}
        title="强制断开此中继转发会话？"
        description={
          kickTarget
            ? `将立即终止 ${kickTarget.client_name} ↔ ${kickTarget.host_name} 的 TCP 全双工中继转发通道（已转发 ${formatBytes(kickTarget.bytes_h2c + kickTarget.bytes_c2h)}）。`
            : ''
        }
        confirmLabel="立即断开"
        danger
        busy={busy}
        onConfirm={handleKick}
        onCancel={() => setKickTarget(null)}
      />
    </>
  );
}
