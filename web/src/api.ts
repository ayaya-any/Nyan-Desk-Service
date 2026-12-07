import type {
  AccountInfo,
  AccountsListResponse,
  ActionResponse,
  AdminOverviewPayload,
  AuthLoginResponse,
  AuthStatusResponse,
  AuthUser,
  ConfigResponse,
  CreateAccountRequest,
  UpdateAccountRequest,
  UpdateConfigRequest,
  UpdateProfileRequest,
  UpdateProfileResponse,
} from './types';

const TOKEN_STORAGE_KEY = 'nyan_desk_admin_token';

export class UnauthorizedError extends Error {
  constructor() {
    super('身份认证已失效，请重新登录');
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

async function parseErrorMessage(res: Response, fallback: string): Promise<string> {
  try {
    const data = (await res.json()) as { message?: string; error?: string };
    if (data.message) return data.message;
    if (data.error) return data.error;
  } catch {
    // ignore
  }
  return fallback;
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
    throw new Error(await parseErrorMessage(res, `请求失败 (${res.status})`));
  }
  return (await res.json()) as T;
}

export const api = {
  getAuthStatus: () => request<AuthStatusResponse>('/api/admin/auth/status'),

  setupAdmin: async (
    username: string,
    displayName: string,
    password: string,
  ): Promise<AuthLoginResponse> => {
    const res = await fetch('/api/admin/auth/setup', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        username: username.trim(),
        display_name: displayName.trim(),
        password,
      }),
    });
    if (!res.ok) {
      throw new Error(await parseErrorMessage(res, `初始化失败 (${res.status})`));
    }
    const data = (await res.json()) as AuthLoginResponse;
    setStoredToken(data.token);
    return data;
  },

  loginWithPassword: async (username: string, password: string): Promise<AuthLoginResponse> => {
    const res = await fetch('/api/admin/auth/login', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ username: username.trim(), password }),
    });
    if (!res.ok) {
      throw new Error(await parseErrorMessage(res, '用户名或密码不正确，请重试'));
    }
    const data = (await res.json()) as AuthLoginResponse;
    setStoredToken(data.token);
    return data;
  },

  loginWithToken: async (token: string): Promise<AuthLoginResponse> => {
    const res = await fetch('/api/admin/auth/login', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ token: token.trim() }),
    });
    if (!res.ok) {
      throw new Error(await parseErrorMessage(res, '管理令牌不正确，请重试'));
    }
    const data = (await res.json()) as AuthLoginResponse;
    setStoredToken(data.token || token.trim());
    return data;
  },

  logout: async (): Promise<void> => {
    try {
      await request<ActionResponse>('/api/admin/auth/logout', { method: 'POST' });
    } catch {
      // ignore logout transport error
    } finally {
      setStoredToken('');
    }
  },

  getMe: () => request<AuthUser>('/api/admin/auth/me'),

  updateMe: (payload: UpdateProfileRequest) =>
    request<UpdateProfileResponse>('/api/admin/auth/me', {
      method: 'PUT',
      body: JSON.stringify(payload),
    }),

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

  listAccounts: () => request<AccountsListResponse>('/api/admin/accounts'),

  createAccount: (payload: CreateAccountRequest) =>
    request<{ ok: boolean; message: string; account: AccountInfo }>('/api/admin/accounts', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),

  updateAccount: (id: string, payload: UpdateAccountRequest) =>
    request<{ ok: boolean; message: string; account: AccountInfo }>(
      `/api/admin/accounts/${encodeURIComponent(id)}`,
      {
        method: 'PUT',
        body: JSON.stringify(payload),
      },
    ),

  deleteAccount: (id: string) =>
    request<ActionResponse>(`/api/admin/accounts/${encodeURIComponent(id)}`, {
      method: 'DELETE',
    }),

  createEventSource: (): EventSource => {
    const token = getStoredToken();
    const qs = token ? `?token=${encodeURIComponent(token)}` : '';
    return new EventSource(`/api/admin/stream${qs}`);
  },
};
