import { type ApiResult, errorText } from "./errors";
import type { paths } from "./schema";

type PathsWithGet = {
  [K in keyof paths]: paths[K] extends { get: unknown } ? K : never;
}[keyof paths];

type PathParams<P extends PathsWithGet> = paths[P] extends {
  get: { parameters: { path: infer Params } };
}
  ? Params
  : Record<string, never>;

type GetResponse<P extends PathsWithGet> = paths[P] extends {
  get: { responses: { 200: { content: { "application/json": infer Body } } } };
}
  ? Body
  : unknown;

export type ServerGetOptions = {
  tags: string[];
  revalidate?: number | false;
};

type NextFetchInit = RequestInit & {
  next?: {
    tags: string[];
    revalidate?: number | false;
  };
};

const TIMEOUT_MS = 5000;

function interpolatePath(template: string, params: Record<string, unknown>): string {
  return template.replace(/\{([^}]+)\}/g, (_match, key: string) =>
    encodeURIComponent(String(params[key] ?? "")),
  );
}

function resolveServerUrl(baseRaw: string, resolvedPath: string): string {
  const base = baseRaw.replace(/\/+$/, "");
  const normalizedBase = base.endsWith("/api/v1") ? base.slice(0, -"/api/v1".length) : base;
  return `${normalizedBase}${resolvedPath}`;
}

async function mapErrorResponse(res: Response): Promise<ApiResult<never>> {
  const headerReqId = res.headers.get("x-request-id") ?? undefined;
  try {
    const body = (await res.json()) as {
      error?: { code?: string; requestId?: string };
    };
    const code = body.error?.code ?? "internal.error";
    const requestId = body.error?.requestId ?? headerReqId;
    return {
      ok: false,
      error: {
        code,
        message: errorText(code, requestId),
        requestId,
        status: res.status,
      },
    };
  } catch {
    return {
      ok: false,
      error: {
        code: "internal.error",
        message: errorText("internal.error", headerReqId),
        requestId: headerReqId,
        status: res.status,
      },
    };
  }
}

export const serverApi = {
  async get<P extends PathsWithGet>(
    pathTemplate: P,
    params: PathParams<P>,
    opts: ServerGetOptions,
  ): Promise<ApiResult<GetResponse<P>>> {
    const base = process.env.VOCUC_INTERNAL_API_URL ?? "";
    const url = resolveServerUrl(base, interpolatePath(pathTemplate, params as Record<string, unknown>));
    const controller = new AbortController();
    const timer = setTimeout(() => controller.abort(), TIMEOUT_MS);
    try {
      const next: { tags: string[]; revalidate?: number | false } = {
        tags: opts.tags,
      };
      if (opts.revalidate !== undefined) {
        next.revalidate = opts.revalidate;
      }
      const init: NextFetchInit = {
        method: "GET",
        credentials: "omit",
        signal: controller.signal,
        next,
      };
      const res = await fetch(url, init);
      if (!res.ok) {
        return await mapErrorResponse(res);
      }
      const data = (await res.json()) as GetResponse<P>;
      return { ok: true, data };
    } catch {
      return {
        ok: false,
        error: {
          code: "network.unavailable",
          message: errorText("network.unavailable"),
          status: 0,
        },
      };
    } finally {
      clearTimeout(timer);
    }
  },
};
