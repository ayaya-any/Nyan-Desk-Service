import type {
  ActionResponse,
  AdminOverviewPayload,
  AuthStatusResponse,
  ConfigResponse,
  UpdateConfigRequest,
} from './types';

const TOKEN_STORAGE_KEY = 'nyan_desk_admin_token';

export class UnauthorizedError extends Error {
  constructor() {
    super('管理员认证已失效，请重新登录');
    this.name = 'UnauthorizedError';
  }
}

export function getStoredToken(): string {
  try {
    return localStorage.getItem(TOKEN_STORAGE_KEY) ?? '';
  } catch {
    return '';
  }
}

export function setStoredToken(token: string): void {
  try {
    if (token.trim()) {
      localStorage.setItem(TOKEN_STORAGE_KEY, token.trim());
    } else {
      localStorage.removeItem(TOKEN_STORAGE_KEY);
    }
  } catch {
    // ignore storage errors
  }
}

async function request<T>(path: string, init?: RequestInit): Promise<T> {
  const token = getStoredToken();
  const headers = new Headers(init?.headers ?? {});
  if (!headers.has('Content-Type') && init?.body) {
    headers.set('Content-Type', 'application/json');
  }
  if (token) {
    headers.set('Authorization', `Bearer ${token}`);
  }

  const res = await fetch(path, {
    ...init,
    headers,
  });

  if (res.status === 401) {
    throw new UnauthorizedError();
  }
  if (!res.ok) {
    let msg = `请求失败 (${res.status})`;
    try {
      const data = (await res.json()) as { message?: string; error?: string };
      if (data.message) msg = data.message;
      else if (data.error) msg = data.error;
    } catch {
      // ignore
    }
    throw new Error(msg);
  }
  return (await res.json()) as T;
}

export const api = {
  getAuthStatus: () => request<AuthStatusResponse>('/api/admin/auth/status'),

  login: async (token: string): Promise<ActionResponse> => {
    const res = await fetch('/api/admin/auth/login', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ token }),
    });
    if (res.status === 401) {
      throw new Error('管理令牌不正确，请重试');
    }
    if (!res.ok) {
      throw new Error(`登录失败 (${res.status})`);
    }
    setStoredToken(token);
    return (await res.json()) as ActionResponse;
  },

  getOverview: () => request<AdminOverviewPayload>('/api/admin/overview'),

  kickPeer: (deviceId: string) =>
    request<ActionResponse>(`/api/admin/peers/${encodeURIComponent(deviceId)}/kick`, {
      method: 'POST',
    }),

  kickRelay: (token: string) =>
    request<ActionResponse>(`/api/admin/relays/${encodeURIComponent(token)}/kick`, {
      method: 'POST',
    }),

  blockTarget: (kind: 'device' | 'ip', value: string) =>
    request<ActionResponse>('/api/admin/acl/block', {
      method: 'POST',
      body: JSON.stringify({ kind, value }),
    }),

  unblockTarget: (kind: 'device' | 'ip', value: string) =>
    request<ActionResponse>('/api/admin/acl/unblock', {
      method: 'POST',
      body: JSON.stringify({ kind, value }),
    }),

  getConfig: () => request<ConfigResponse>('/api/admin/config'),

  updateConfig: (payload: UpdateConfigRequest) =>
    request<ConfigResponse>('/api/admin/config', {
      method: 'PUT',
      body: JSON.stringify(payload),
    }),

  createEventSource: (): EventSource => {
    const token = getStoredToken();
    const qs = token ? `?token=${encodeURIComponent(token)}` : '';
    return new EventSource(`/api/admin/stream${qs}`);
  },
};
