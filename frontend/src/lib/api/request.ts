/** What serverApi and browserApi share: types from the generated schema, URLs, error mapping. */
import { errorText, type ApiResult } from "./errors";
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

function failure(code: string, status: number, requestId?: string): ApiResult<never> {
  return { ok: false, error: { code, message: errorText(code, requestId), requestId, status } };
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
    return { ok: true, data: body as T };
  }
  const envelope = (body as { error?: { code?: unknown; requestId?: string } } | null | undefined)?.error;
  return failure(
    typeof envelope?.code === "string" ? envelope.code : "internal.error",
    response.status,
    envelope?.requestId ?? response.headers.get("x-request-id") ?? undefined,
  );
}

/** `fetch` resolves these as path segments, encoded or not, and would call another endpoint. */
const UNSAFE_SEGMENTS = ["", ".", ".."];

/**
 * GET for both clients. Path parameters come from the address bar: one that would change the
 * path is answered as not found, without a request.
 */
export async function sendGet<T>(
  origin: string,
  path: string,
  params: object,
  init: RequestOptions,
): Promise<ApiResult<T>> {
  if (Object.values(params).some((value) => UNSAFE_SEGMENTS.includes(String(value)))) {
    return failure("server.not_found", 404);
  }
  return send(origin + apiPath(path, params), { ...init, method: "GET" });
}
