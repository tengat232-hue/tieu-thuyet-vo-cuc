import { type ApiResult, errorText } from "./errors";

function normalizeApiPath(rawPath: string, params?: Record<string, unknown>): string {
  const expanded = params
    ? rawPath.replace(/\{([^}]+)\}/g, (_match, key: string) =>
        encodeURIComponent(String(params[key] ?? "")),
      )
    : rawPath;
  return expanded.startsWith("/api/v1/") ? expanded : `/api/v1${expanded}`;
}

async function parseResponse<T>(res: Response): Promise<ApiResult<T>> {
  if (res.ok) {
    if (res.status === 204) {
      return { ok: true, data: undefined as T };
    }
    const data = (await res.json()) as T;
    return { ok: true, data };
  }
  const requestId = res.headers.get("x-request-id") ?? undefined;
  return {
    ok: false,
    error: {
      code: "internal.error",
      message: errorText("internal.error", requestId),
      requestId,
      status: res.status,
    },
  };
}

export const browserApi = {
  async get<T = unknown>(
    rawPath: string,
    params?: Record<string, unknown>,
  ): Promise<ApiResult<T>> {
    const url = normalizeApiPath(rawPath, params);
    const res = await fetch(url, {
      method: "GET",
      credentials: "same-origin",
    });
    return parseResponse<T>(res);
  },

  async post<T = unknown>(rawPath: string, body: unknown): Promise<ApiResult<T>> {
    const url = normalizeApiPath(rawPath);
    const res = await fetch(url, {
      method: "POST",
      credentials: "same-origin",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(body),
    });
    return parseResponse<T>(res);
  },

  beacon(rawPath: string, body: unknown): boolean {
    const url = normalizeApiPath(rawPath);
    const blob = new Blob([JSON.stringify(body)], {
      type: "text/plain;charset=UTF-8",
    });
    return navigator.sendBeacon(url, blob);
  },
};
