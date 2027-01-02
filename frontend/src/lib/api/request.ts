/** What serverApi and browserApi share: types from the generated schema, URLs, error mapping. */
import { errorText, type ApiError, type ApiResult } from "./errors";
import type { paths } from "./schema";

export type PathsWith<Method extends string> = {
  [P in keyof paths]: paths[P] extends Record<Method, { responses: unknown }> ? P : never;
}[keyof paths];

export type Operation<P, Method extends string> = P extends keyof paths
  ? Method extends keyof paths[P]
    ? paths[P][Method]
    : never
  : never;

type JsonBody<T> = T extends { content: { "application/json": infer Body } } ? Body : undefined;

export type SuccessBody<Op> = Op extends { responses: infer R }
  ? JsonBody<R[keyof R & (200 | 201 | 202 | 204)]>
  : never;

export type RequestBody<Op> = Op extends { requestBody?: infer Body } ? JsonBody<Body> : undefined;

export type PathParams<Op> = Op extends { parameters: { path: infer Params extends object } }
  ? Params
  : Record<string, never>;

export type RequestOptions = RequestInit & {
  next?: { tags: string[]; revalidate?: number | false };
};

const PREFIX = "/api/v1";

/** Fills `{name}` placeholders and adds the `/api/v1` prefix unless the path has it. */
export function apiPath(path: string, params: object = {}): string {
  const full = path.startsWith(`${PREFIX}/`) ? path : PREFIX + path;
  return Object.entries(params).reduce(
    (url, [name, value]) => url.replace(`{${name}}`, encodeURIComponent(String(value))),
    full,
  );
}

export type Query = Record<string, string | number | boolean | null | undefined>;

/** `?a=1&b=2`, or nothing; what is undefined or null is left out. */
export function queryText(query: Query = {}): string {
  const given = Object.entries(query).filter(([, value]) => value !== undefined && value !== null);
  const text = new URLSearchParams(given.map(([key, value]) => [key, String(value)])).toString();
  return text ? `?${text}` : "";
}

function failure(code: string, status: number, requestId?: string, more: Partial<ApiError> = {}): ApiResult<never> {
  return { ok: false, error: { code, message: errorText(code, requestId), requestId, status, ...more } };
}

/** Only texts; nothing at all without one. */
function fieldsOf(value: unknown): Record<string, string> | undefined {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return undefined;
  const texts = Object.entries(value).filter((entry): entry is [string, string] => typeof entry[1] === "string");
  return texts.length > 0 ? Object.fromEntries(texts) : undefined;
}

function secondsOf(header: string | null): number | undefined {
  return header !== null && /^\d+$/.test(header) ? Number(header) : undefined;
}

function parseJson(text: string): unknown {
  try {
    return JSON.parse(text);
  } catch {
    return undefined;
  }
}

/** Never rejects: every failure becomes an ApiError. */
export async function send<T>(url: string, init: RequestOptions): Promise<ApiResult<T>> {
  let response: Response;
  let text: string;
  try {
    response = await fetch(url, init);
    text = await response.text();
  } catch {
    return failure("network.unavailable", 0);
  }
  const body = parseJson(text);
  // An empty 2xx body (204) is a success without data; a 2xx body that is not JSON is not.
  if (response.ok && (text === "" || body !== undefined)) {
    const etag = response.headers.get("etag");
    return etag === null ? { ok: true, data: body as T } : { ok: true, data: body as T, etag };
  }
  const envelope = (
    body as { error?: { code?: unknown; requestId?: string; fields?: unknown; details?: unknown } } | null | undefined
  )?.error;
  return failure(
    typeof envelope?.code === "string" ? envelope.code : "internal.error",
    response.status,
    envelope?.requestId ?? response.headers.get("x-request-id") ?? undefined,
    {
      fields: fieldsOf(envelope?.fields),
      details: envelope?.details,
      retryAfter: secondsOf(response.headers.get("retry-after")),
    },
  );
}

/** `fetch` resolves these as path segments, encoded or not, and would call another endpoint. */
const UNSAFE_SEGMENTS = ["", ".", ".."];

export function notFoundFor(params: object): ApiResult<never> | null {
  const unsafe = Object.values(params).some((value) => UNSAFE_SEGMENTS.includes(String(value)));
  return unsafe ? failure("server.not_found", 404) : null;
}

export const csrfRefused = () => failure("auth.csrf", 403);

/**
 * GET for both clients. Path parameters come from the address bar: one that would change the
 * path is answered as not found, without a request.
 */
export async function sendGet<T>(
  origin: string,
  path: string,
  params: object,
  init: RequestOptions,
  query?: Query,
): Promise<ApiResult<T>> {
  return notFoundFor(params) ?? send(origin + apiPath(path, params) + queryText(query), { ...init, method: "GET" });
}
