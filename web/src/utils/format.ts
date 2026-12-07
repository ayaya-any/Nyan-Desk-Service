import type { NatType } from '../types';

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 B';
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  const idx = Math.min(Math.floor(Math.log(bytes) / Math.log(1024)), units.length - 1);
  const val = bytes / 1024 ** idx;
  return `${val >= 100 || idx === 0 ? val.toFixed(0) : val.toFixed(val >= 10 ? 1 : 2)} ${units[idx]}`;
}

export function formatBps(bytesPerSec: number): string {
  if (!Number.isFinite(bytesPerSec) || bytesPerSec <= 0) return '0 B/s';
  if (bytesPerSec >= 1024 * 1024) {
    const mbps = (bytesPerSec * 8) / (1000 * 1000);
    return `${formatBytes(bytesPerSec)}/s (${mbps.toFixed(1)} Mbps)`;
  }
  return `${formatBytes(bytesPerSec)}/s`;
}

export function formatRateCompact(bytesPerSec: number): string {
  if (!Number.isFinite(bytesPerSec) || bytesPerSec <= 0) return '0 B/s';
  return `${formatBytes(bytesPerSec)}/s`;
}

export function formatDuration(totalSecs: number): string {
  const s = Math.max(0, Math.floor(totalSecs));
  const days = Math.floor(s / 86400);
  const hours = Math.floor((s % 86400) / 3600);
  const mins = Math.floor((s % 3600) / 60);
  const secs = s % 60;
  if (days > 0) return `${days}天 ${hours}时 ${mins}分`;
  if (hours > 0) return `${hours}时 ${mins}分 ${secs}秒`;
  if (mins > 0) return `${mins}分 ${secs}秒`;
  return `${secs}秒`;
}

export function formatDeviceId(raw: string): string {
  const clean = raw.replace(/\s+/g, '');
  if (clean.length === 9) {
    return `${clean.slice(0, 3)} ${clean.slice(3, 6)} ${clean.slice(6, 9)}`;
  }
  return raw;
}

export function formatClockTime(timestampMs: number): string {
  const d = new Date(timestampMs);
  return d.toLocaleTimeString('zh-CN', {
    hour12: false,
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
  });
}

export function formatDateTime(timestampMs: number): string {
  const d = new Date(timestampMs);
  return d.toLocaleString('zh-CN', {
    hour12: false,
    month: '2-digit',
    day: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
  });
}

export function natMeta(nat: NatType): {
  label: string;
  tone: 'success' | 'warning' | 'neutral';
  hint: string;
} {
  switch (nat) {
    case 'open_or_cone':
      return {
        label: 'Open / Cone NAT',
        tone: 'success',
        hint: '适合 UDP P2P 打洞直连',
      };
    case 'symmetric':
      return {
        label: 'Symmetric NAT',
        tone: 'warning',
        hint: '对称型 NAT，高概率回落 TCP 中继',
      };
    default:
      return {
        label: '未探测',
        tone: 'neutral',
        hint: '尚未完成双端口 STUN 探测',
      };
  }
}

export function eventCategoryLabel(category: string): string {
  const map: Record<string, string> = {
    peer: '设备信令',
    punch: 'P2P 打洞',
    relay: '中继转发',
    security: '安全风控',
    config: '系统配置',
    account: '账号权限',
  };
  return map[category] ?? category;
}
