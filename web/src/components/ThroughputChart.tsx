import { useMemo, useState } from 'react';
import { Activity, Users } from 'lucide-react';
import type { TimeSeriesPoint } from '../types';
import { formatClockTime, formatRateCompact } from '../utils/format';

interface ThroughputChartProps {
  history: TimeSeriesPoint[];
}

type ChartMode = 'throughput' | 'concurrency';

export function ThroughputChart({ history }: ThroughputChartProps) {
  const [mode, setMode] = useState<ChartMode>('throughput');
  const [hoverIdx, setHoverIdx] = useState<number | null>(null);

  const width = 680;
  const height = 220;
  const pad = { top: 18, right: 16, bottom: 28, left: 56 };
  const plotW = width - pad.left - pad.right;
  const plotH = height - pad.top - pad.bottom;

  const points = useMemo(() => {
    if (history.length >= 2) return history;
    const now = Date.now();
    const base = history[0] ?? {
      timestamp_ms: now,
      bytes_per_sec: 0,
      online_peers: 0,
      active_relays: 0,
      stun_per_sec: 0,
    };
    return [
      { ...base, timestamp_ms: base.timestamp_ms - 2000 },
      base,
    ];
  }, [history]);

  const maxValue = useMemo(() => {
    if (mode === 'throughput') {
      const m = Math.max(...points.map((p) => p.bytes_per_sec), 1024);
      return m * 1.18;
    }
    const m = Math.max(...points.map((p) => Math.max(p.online_peers, p.active_relays)), 4);
    return Math.ceil(m * 1.25);
  }, [points, mode]);

  const coords = useMemo(() => {
    const step = points.length > 1 ? plotW / (points.length - 1) : plotW;
    return points.map((p, idx) => {
      const x = pad.left + idx * step;
      const primaryVal = mode === 'throughput' ? p.bytes_per_sec : p.online_peers;
      const secondaryVal = mode === 'throughput' ? 0 : p.active_relays;
      const y = pad.top + plotH - (primaryVal / maxValue) * plotH;
      const y2 = pad.top + plotH - (secondaryVal / maxValue) * plotH;
      return { x, y, y2, point: p };
    });
  }, [points, mode, maxValue, plotW, plotH, pad.left, pad.top]);

  const linePath = useMemo(() => {
    if (coords.length === 0) return '';
    return coords
      .map((c, i) => `${i === 0 ? 'M' : 'L'} ${c.x.toFixed(1)} ${c.y.toFixed(1)}`)
      .join(' ');
  }, [coords]);

  const secondaryPath = useMemo(() => {
    if (mode !== 'concurrency' || coords.length === 0) return '';
    return coords
      .map((c, i) => `${i === 0 ? 'M' : 'L'} ${c.x.toFixed(1)} ${c.y2.toFixed(1)}`)
      .join(' ');
  }, [coords, mode]);

  const areaPath = useMemo(() => {
    if (coords.length === 0) return '';
    const first = coords[0];
    const last = coords[coords.length - 1];
    const baseY = pad.top + plotH;
    return `${linePath} L ${last.x.toFixed(1)} ${baseY} L ${first.x.toFixed(1)} ${baseY} Z`;
  }, [coords, linePath, pad.top, plotH]);

  const yTicks = [0, 0.33, 0.66, 1].map((ratio) => {
    const val = maxValue * ratio;
    const y = pad.top + plotH - ratio * plotH;
    const label =
      mode === 'throughput' ? formatRateCompact(val) : `${Math.round(val)}`;
    return { y, label };
  });

  const hovered = hoverIdx !== null ? coords[hoverIdx] : null;
  const peakBps = Math.max(...points.map((p) => p.bytes_per_sec), 0);

  return (
    <div className="m3-card">
      <div className="m3-card-header" style={{ flexWrap: 'wrap' }}>
        <div>
          <h2 className="m3-card-title">
            {mode === 'throughput' ? <Activity size={18} /> : <Users size={18} />}
            实时遥测趋势（近 2 分钟）
          </h2>
          <p className="m3-card-desc">
            {mode === 'throughput'
              ? `2 秒采样窗口 · 窗口峰值速率 ${formatRateCompact(peakBps)}`
              : '蓝色实线为在线设备数，青色虚线为活跃中继桥接数'}
          </p>
        </div>

        <div className="m3-segmented" role="tablist" aria-label="图表指标切换">
          <button
            type="button"
            className={mode === 'throughput' ? 'active' : ''}
            onClick={() => setMode('throughput')}
          >
            中继吞吐
          </button>
          <button
            type="button"
            className={mode === 'concurrency' ? 'active' : ''}
            onClick={() => setMode('concurrency')}
          >
            设备与并发
          </button>
        </div>
      </div>

      <div style={{ position: 'relative', width: '100%' }}>
        <svg
          viewBox={`0 0 ${width} ${height}`}
          style={{ width: '100%', height: 'auto', display: 'block', overflow: 'visible' }}
          onMouseLeave={() => setHoverIdx(null)}
        >
          <defs>
            <linearGradient id="m3AreaFill" x1="0" y1="0" x2="0" y2="1">
              <stop offset="0%" stopColor="var(--md-sys-color-primary)" stopOpacity="0.28" />
              <stop offset="100%" stopColor="var(--md-sys-color-primary)" stopOpacity="0.02" />
            </linearGradient>
          </defs>

          {/* Horizontal Grid Lines */}
          {yTicks.map((t, i) => (
            <g key={i}>
              <line
                x1={pad.left}
                x2={width - pad.right}
                y1={t.y}
                y2={t.y}
                stroke="var(--md-sys-color-outline-variant)"
                strokeOpacity="0.55"
                strokeDasharray={i === 0 ? undefined : '4 4'}
              />
              <text
                x={pad.left - 8}
                y={t.y + 4}
                textAnchor="end"
                fontSize="11"
                fill="var(--md-sys-color-on-surface-variant)"
              >
                {t.label}
              </text>
            </g>
          ))}

          {/* X-axis start/mid/end time labels */}
          {[0, Math.floor(coords.length / 2), coords.length - 1]
            .filter((v, i, arr) => arr.indexOf(v) === i && coords[v])
            .map((idx) => (
              <text
                key={idx}
                x={coords[idx].x}
                y={height - 6}
                textAnchor={idx === 0 ? 'start' : idx === coords.length - 1 ? 'end' : 'middle'}
                fontSize="11"
                fill="var(--md-sys-color-on-surface-variant)"
              >
                {formatClockTime(coords[idx].point.timestamp_ms)}
              </text>
            ))}

          {/* Area & Lines */}
          <path d={areaPath} fill="url(#m3AreaFill)" />
          <path
            d={linePath}
            fill="none"
            stroke="var(--md-sys-color-primary)"
            strokeWidth="2.5"
            strokeLinejoin="round"
            strokeLinecap="round"
          />

          {mode === 'concurrency' && secondaryPath && (
            <path
              d={secondaryPath}
              fill="none"
              stroke="var(--md-sys-color-tertiary)"
              strokeWidth="2.2"
              strokeDasharray="6 4"
              strokeLinejoin="round"
              strokeLinecap="round"
            />
          )}

          {/* Hover Vertical Marker */}
          {hovered && (
            <g>
              <line
                x1={hovered.x}
                x2={hovered.x}
                y1={pad.top}
                y2={pad.top + plotH}
                stroke="var(--md-sys-color-primary)"
                strokeOpacity="0.45"
                strokeDasharray="3 3"
              />
              <circle
                cx={hovered.x}
                cy={hovered.y}
                r="5"
                fill="var(--md-sys-color-primary)"
                stroke="var(--md-sys-color-surface-container-lowest)"
                strokeWidth="2.5"
              />
              {mode === 'concurrency' && (
                <circle
                  cx={hovered.x}
                  cy={hovered.y2}
                  r="4.5"
                  fill="var(--md-sys-color-tertiary)"
                  stroke="var(--md-sys-color-surface-container-lowest)"
                  strokeWidth="2"
                />
              )}
            </g>
          )}

          {/* Invisible Interactive Hover Hit Strips */}
          {coords.map((c, idx) => {
            const bandW = plotW / Math.max(coords.length - 1, 1);
            return (
              <rect
                key={idx}
                x={Math.max(pad.left, c.x - bandW / 2)}
                y={pad.top}
                width={bandW}
                height={plotH}
                fill="transparent"
                style={{ cursor: 'crosshair' }}
                onMouseEnter={() => setHoverIdx(idx)}
              />
            );
          })}
        </svg>

        {/* Floating M3 Tooltip */}
        {hovered && (
          <div
            style={{
              position: 'absolute',
              top: 10,
              right: 16,
              padding: '8px 14px',
              borderRadius: 14,
              backgroundColor: 'var(--md-sys-color-inverse-surface)',
              color: 'var(--md-sys-color-inverse-on-surface)',
              fontSize: 12,
              pointerEvents: 'none',
              display: 'flex',
              alignItems: 'center',
              gap: 14,
              boxShadow: '0 6px 20px rgba(0,0,0,0.18)',
            }}
          >
            <span className="mono">{formatClockTime(hovered.point.timestamp_ms)}</span>
            {mode === 'throughput' ? (
              <strong className="mono">{formatRateCompact(hovered.point.bytes_per_sec)}</strong>
            ) : (
              <>
                <span>
                  在线设备 <strong className="mono">{hovered.point.online_peers}</strong>
                </span>
                <span>
                  活跃中继 <strong className="mono">{hovered.point.active_relays}</strong>
                </span>
              </>
            )}
          </div>
        )}
      </div>
    </div>
  );
}
