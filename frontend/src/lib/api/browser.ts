import type { ApiResult } from "./errors";
import {
  apiPath,
  send,
  type Operation,
  type PathParams,
  type PathsWith,
  type RequestBody,
  type SuccessBody,
} from "./request";

/** A path from the schema gets its generated type; any other path is `unknown`. */
type PostBody<P> = P extends PathsWith<"post"> ? RequestBody<Operation<P, "post">> : unknown;
type PostResult<P> = P extends PathsWith<"post"> ? SuccessBody<Operation<P, "post">> : unknown;

/** For client components: same-origin `/api/v1`, the browser sends its own cookies. */
export const browserApi = {
  get<P extends PathsWith<"get">>(
    path: P,
    params: PathParams<Operation<P, "get">>,
  ): Promise<ApiResult<SuccessBody<Operation<P, "get">>>> {
    return send(apiPath(path, params), { method: "GET", credentials: "same-origin" });
  },

  post<P extends string>(path: P, body: PostBody<P>): Promise<ApiResult<PostResult<P>>> {
    return send(apiPath(path), {
      method: "POST",
      credentials: "same-origin",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(body),
    });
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
