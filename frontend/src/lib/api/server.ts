import type { ApiResult } from "./errors";
import { apiPath, send, type Operation, type PathParams, type PathsWith, type SuccessBody } from "./request";

export type { ApiError, ApiResult } from "./errors";

const TIMEOUT_MS = 5_000;

export type ServerRequest = {
  /** Built with `tags` from `src/lib/cache-tags.ts`. */
  tags: string[];
  revalidate?: number | false;
};

/** The backend's origin; the variable may end with `/api/v1`, `/`, or neither. */
function backendOrigin(): string {
  const base = process.env.VOCUC_INTERNAL_API_URL;
  if (!base) throw new Error("VOCUC_INTERNAL_API_URL is not set");
  return base.replace(/(\/api\/v1)?\/*$/, "");
}

/**
 * For server components. Cached pages are the same for every reader, so it never reads or
 * sends cookies (FRONTEND-ARCHITECTURE §3).
 */
export const serverApi = {
  async get<P extends PathsWith<"get">>(
    path: P,
    params: PathParams<Operation<P, "get">>,
    { tags, revalidate }: ServerRequest,
  ): Promise<ApiResult<SuccessBody<Operation<P, "get">>>> {
    const url = backendOrigin() + apiPath(path, params);
    const controller = new AbortController();
    const timer = setTimeout(() => controller.abort(), TIMEOUT_MS);
    try {
      return await send(url, {
        method: "GET",
        credentials: "omit",
        signal: controller.signal,
        next: revalidate === undefined ? { tags } : { tags, revalidate },
      });
    } finally {
      clearTimeout(timer);
    }
  },
};
