import { errorText, type ApiResult } from "./errors";
import type { components } from "./schema";

/**
 * Account + library calls from the browser (Release 0.9 step 3): same-origin
 * `/api/v1`, session cookie sent by the browser, CSRF double-submit token
 * (PL-02) on every write. Never rejects: failures become an ApiError with
 * Vietnamese text, like `browserApi`.
 */

export type Me = components["schemas"]["MeDto"];
export type LibraryItem = components["schemas"]["LibraryItemDto"];
export type StoryState = components["schemas"]["StoryStateDto"];
export type Bookmark = components["schemas"]["BookmarkDto"];

function cookieValue(name: string): string | null {
  for (const pair of document.cookie.split(";")) {
    const [key, ...rest] = pair.trim().split("=");
    if (key === name && rest.length > 0) return rest.join("=");
  }
  return null;
}

/** The hint cookie (ADR-006): a session probably exists. */
export function loggedInHint(): boolean {
  return cookieValue("vc_li") === "1";
}

async function csrfToken(): Promise<string | null> {
  const existing = cookieValue("__Host-vc_csrf") ?? cookieValue("vc_csrf");
  if (existing) return existing;
  try {
    await fetch("/api/v1/auth/csrf", { credentials: "same-origin" });
  } catch {
    return null;
  }
  return cookieValue("__Host-vc_csrf") ?? cookieValue("vc_csrf");
}

function failure<T>(code: string, status: number, requestId?: string): ApiResult<T> {
  return { ok: false, error: { code, message: errorText(code, requestId), requestId, status } };
}

export async function accountApi<T>(
  method: "GET" | "POST" | "PUT" | "PATCH" | "DELETE",
  path: string,
  body?: unknown,
): Promise<ApiResult<T>> {
  const headers: Record<string, string> = {};
  if (body !== undefined) headers["content-type"] = "application/json";
  if (method !== "GET") {
    const token = await csrfToken();
    if (token) headers["x-csrf-token"] = token;
  }
  let response: Response;
  let text: string;
  try {
    response = await fetch(`/api/v1${path}`, {
      signal: AbortSignal.timeout(10_000),
      method,
      credentials: "same-origin",
      headers,
      body: body === undefined ? undefined : JSON.stringify(body),
    });
    text = await response.text();
  } catch {
    return failure("network.unavailable", 0);
  }
  let parsed: unknown;
  try {
    parsed = text === "" ? undefined : JSON.parse(text);
  } catch {
    parsed = undefined;
  }
  if (response.ok && (text === "" || parsed !== undefined)) {
    return { ok: true, data: parsed as T };
  }
  const envelope = (parsed as { error?: { code?: unknown; requestId?: string } } | undefined)
    ?.error;
  return failure(
    typeof envelope?.code === "string" ? envelope.code : "internal.error",
    response.status,
    envelope?.requestId ?? response.headers.get("x-request-id") ?? undefined,
  );
}

export const getMe = () => accountApi<Me>("GET", "/me");
export const getLibrary = (shelf?: string) =>
  accountApi<{ items: LibraryItem[] }>(
    "GET",
    shelf ? `/me/library?shelf=${encodeURIComponent(shelf)}` : "/me/library",
  );
export const getRecent = () => accountApi<{ items: LibraryItem[] }>("GET", "/me/library/recent");
export const getBookmarks = () => accountApi<{ items: Bookmark[] }>("GET", "/me/bookmarks");
export const getStoryState = (storyId: string) =>
  accountApi<StoryState>("GET", `/me/story-state/${encodeURIComponent(storyId)}`);

/** Raw-bytes upload (cover image) with the same CSRF double-submit token. */
export async function accountUpload<T>(path: string, file: File): Promise<ApiResult<T>> {
  const token = await csrfToken();
  let response: Response;
  try {
    response = await fetch(`/api/v1${path}`, {
      signal: AbortSignal.timeout(30_000),
      method: "POST",
      credentials: "same-origin",
      headers: token ? { "x-csrf-token": token } : {},
      body: file,
    });
  } catch {
    return failure("network.unavailable", 0);
  }
  const text = await response.text();
  let parsed: unknown;
  try {
    parsed = text === "" ? undefined : JSON.parse(text);
  } catch {
    parsed = undefined;
  }
  if (response.ok && parsed !== undefined) return { ok: true, data: parsed as T };
  const envelope = (parsed as { error?: { code?: unknown; requestId?: string } } | undefined)
    ?.error;
  return failure(
    typeof envelope?.code === "string" ? envelope.code : "internal.error",
    response.status,
    envelope?.requestId ?? response.headers.get("x-request-id") ?? undefined,
  );
}
