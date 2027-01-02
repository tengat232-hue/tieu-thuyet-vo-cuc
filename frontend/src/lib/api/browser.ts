import { clearHint } from "../auth/hint";
import type { ApiResult } from "./errors";
import {
  apiPath,
  csrfRefused,
  queryText,
  send,
  sendGet,
  type Operation,
  type PathParams,
  type PathsWith,
  type Query,
  type RequestBody,
  type RequestOptions,
  type SuccessBody,
} from "./request";

/** A path from the schema gets its generated type; any other path is `unknown`. */
type PostBody<P> = P extends PathsWith<"post"> ? RequestBody<Operation<P, "post">> : unknown;
type PostResult<P> = P extends PathsWith<"post"> ? SuccessBody<Operation<P, "post">> : unknown;

export type SendOptions = {
  params?: Record<string, string>;
  query?: Query;
  ifMatch?: string;
  idempotencyKey?: string;
  signal?: AbortSignal;
  /** The request survives the closing of the page. */
  keepalive?: boolean;
};

/** An answer that says "no session" ends it for the whole tab: `useMe` and the header watch the hint. */
function watch<T>(result: ApiResult<T>): ApiResult<T> {
<<<<<<< HEAD
  if (!result.ok && result.error.status === 401) {
    for (const listener of ended) listener();
=======
  if (!result.ok && result.error.status === 401 && result.error.code === "auth.required") {
    clearHint();
>>>>>>> verify/fe-02-ref
  }
  return result;
}

/** The value the cookie has now: another tab may have got a new one. */
function csrfToken(): string | undefined {
  return /(?:^|; )__Host-vc_csrf=([^;]+)/.exec(document.cookie)?.[1];
}

let csrf: Promise<ApiResult<unknown>> | null = null;

function askCsrf(): Promise<ApiResult<unknown>> {
  csrf ??= send<unknown>(apiPath("/auth/csrf"), { method: "GET", credentials: "same-origin" }).then((result) => {
    if (!result.ok) csrf = null;
    return result;
  });
  return csrf;
}

/** These two check the origin themselves (PL-02). */
const WITHOUT_TOKEN = ["/api/v1/reads", "/api/v1/presence"];

async function write<T>(method: string, path: string, body: unknown, options: SendOptions = {}): Promise<ApiResult<T>> {
<<<<<<< HEAD
  const { params = {}, query, ifMatch, idempotencyKey, signal } = options;
=======
  const { params = {}, query, ifMatch, idempotencyKey, signal, keepalive } = options;
  const wrong = notFoundFor(params);
  if (wrong) return wrong;
>>>>>>> verify/fe-02-ref
  const url = apiPath(path, params);
  const raw = body instanceof Blob || body instanceof FormData;
  const attempt = async (token?: string) => {
    const headers: Record<string, string> = {};
    if (body !== undefined && !raw) headers["content-type"] = "application/json";
    if (ifMatch !== undefined) headers["if-match"] = ifMatch;
    if (idempotencyKey !== undefined) headers["idempotency-key"] = idempotencyKey;
    if (token !== undefined) headers["x-csrf-token"] = token;
    const init: RequestOptions = { method, credentials: "same-origin", headers };
    if (body !== undefined) init.body = raw ? body : JSON.stringify(body);
    if (signal) init.signal = signal;
    if (keepalive !== undefined) init.keepalive = keepalive;
    return watch(await send<T>(url + queryText(query), init));
  };
  if (method === "POST" && WITHOUT_TOKEN.includes(url)) return attempt();

  for (let round = 1; ; round++) {
    const asked = askCsrf();
    const answer = await asked;
    if (!answer.ok) return answer;
    const token = csrfToken();
    const result = token === undefined ? csrfRefused() : await attempt(token);
    if (result.ok || result.error.code !== "auth.csrf" || result.error.status !== 403 || round === 3) return result;
    // Only the first of several refused requests asks for a new token.
    if (csrf === asked) csrf = null;
  }
}

/** For client components: same-origin `/api/v1`, the browser sends its own cookies. */
export const browserApi = {
  async get<P extends PathsWith<"get">>(
    path: P,
    params: PathParams<Operation<P, "get">>,
    options: { query?: Query; signal?: AbortSignal } = {},
  ): Promise<ApiResult<SuccessBody<Operation<P, "get">>>> {
    const init: RequestOptions = { credentials: "same-origin" };
    if (options.signal) init.signal = options.signal;
    return watch(await sendGet<SuccessBody<Operation<P, "get">>>("", path, params, init, options.query));
  },

  post<P extends string>(path: P, body: PostBody<P>, options?: SendOptions): Promise<ApiResult<PostResult<P>>> {
    return write("POST", path, body, options);
  },

  put<P extends PathsWith<"put">>(
    path: P,
    body: RequestBody<Operation<P, "put">>,
    options?: SendOptions,
  ): Promise<ApiResult<SuccessBody<Operation<P, "put">>>> {
    return write("PUT", path, body, options);
  },

  patch<P extends PathsWith<"patch">>(
    path: P,
    body: RequestBody<Operation<P, "patch">>,
    options?: SendOptions,
  ): Promise<ApiResult<SuccessBody<Operation<P, "patch">>>> {
    return write("PATCH", path, body, options);
  },

  delete<P extends PathsWith<"delete">>(
    path: P,
    options?: SendOptions,
  ): Promise<ApiResult<SuccessBody<Operation<P, "delete">>>> {
    return write("DELETE", path, undefined, options);
  },

  /**
   * Fire-and-forget POST that survives leaving the page. `text/plain` keeps it a simple
   * request. Returns false when the browser refuses to queue it.
   */
  beacon(path: string, body: unknown): boolean {
    const data = new Blob([JSON.stringify(body)], { type: "text/plain;charset=UTF-8" });
    return navigator.sendBeacon(apiPath(path), data);
  },
};
