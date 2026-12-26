/**
 * Fake API for tests: answers `fetch` from the OpenAPI types, so a planned
 * answer that does not fit the contract does not compile (FE-01).
 * A request nobody planned is remembered and makes `stop()` throw.
 */
import type { Operation, PathParams, RequestBody, SuccessBody } from "../lib/api/request";
import type { paths } from "../lib/api/schema";

const ERROR = Symbol("fakeError");
const NO_CONTENT = Symbol("fakeNoContent");

export type FakeError = { readonly [ERROR]: true; status: number; code: string };
export type FakeNoContent = { readonly [NO_CONTENT]: true };

export function fakeError(status: number, code: string): FakeError {
  return { [ERROR]: true, status, code };
}

/** Only for routes that answer 204. */
export const noContent: FakeNoContent = { [NO_CONTENT]: true };

type Method = "get" | "post" | "put" | "patch" | "delete";

type RouteKey = {
  [P in keyof paths]: {
    [M in Method]: paths[P] extends Record<M, { responses: unknown }> ? `${Uppercase<M>} ${P & string}` : never;
  }[Method];
}[keyof paths];

type AnswerValue<Op> = [SuccessBody<Op>] extends [undefined]
  ? FakeNoContent | FakeError
  : SuccessBody<Op> | FakeError;

type AnswerFor<K> = K extends `${infer M} ${infer P}`
  ? Operation<P, Lowercase<M>> extends infer Op
    ? AnswerValue<Op> | ((params: PathParams<Op>, body: RequestBody<Op>) => AnswerValue<Op>)
    : never
  : never;

/** Key: `"GET /api/v1/stories/{slug}"`; value: the answer, or `(params, body) => answer`. */
export type FakeAnswers = { [K in RouteKey]?: AnswerFor<K> };

export type FakeApi = {
  calls: { route: string; params: Record<string, string>; body: unknown }[];
  stop(): void;
};

type Planned = {
  route: string;
  method: string;
  names: string[];
  pattern: RegExp;
  answer: unknown;
};

function plan(route: string, answer: unknown): Planned {
  const space = route.indexOf(" ");
  const method = route.slice(0, space);
  const template = route.slice(space + 1);
  const names: string[] = [];
  const source = template
    .split("/")
    .map((segment) => {
      const param = /^\{(.+)\}$/.exec(segment);
      if (param) {
        names.push(param[1]);
        return "([^/]+)";
      }
      return segment.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
    })
    .join("/");
  return { route, method, names, pattern: new RegExp(`^${source}$`), answer };
}

function isFakeError(value: unknown): value is FakeError {
  return typeof value === "object" && value !== null && ERROR in value;
}

function isNoContent(value: unknown): value is FakeNoContent {
  return typeof value === "object" && value !== null && NO_CONTENT in value;
}

function parseBody(body: BodyInit | null | undefined): unknown {
  if (typeof body !== "string" || body === "") return undefined;
  try {
    return JSON.parse(body);
  } catch {
    return body;
  }
}

/** Replaces `globalThis.fetch` until `stop()`; `stop()` throws on an unplanned request. */
export function fakeApi(answers: FakeAnswers): FakeApi {
  const planned = Object.entries(answers).map(([route, answer]) => plan(route, answer));
  const calls: FakeApi["calls"] = [];
  const missed: string[] = [];
  const before = globalThis.fetch;
  let stopped = false;

  globalThis.fetch = async (input: RequestInfo | URL, init?: RequestInit): Promise<Response> => {
    const url = new URL(typeof input === "string" ? input : input instanceof URL ? input.href : input.url, "http://fake.invalid");
    const method = (init?.method ?? (input instanceof Request ? input.method : "GET")).toUpperCase();
    const body =
      init?.body !== undefined
        ? parseBody(init.body)
        : input instanceof Request && method !== "GET"
          ? parseBody(await input.clone().text())
          : undefined;
    for (const candidate of planned) {
      if (candidate.method !== method) continue;
      const match = candidate.pattern.exec(url.pathname);
      if (!match) continue;
      const params = Object.fromEntries(
        candidate.names.map((name, index) => [name, decodeURIComponent(match[index + 1])]),
      );
      calls.push({ route: candidate.route, params, body });
      const value =
        typeof candidate.answer === "function"
          ? (candidate.answer as (params: Record<string, string>, body: unknown) => unknown)(params, body)
          : candidate.answer;
      if (isFakeError(value)) {
        return Response.json(
          { error: { code: value.code, message: value.code, requestId: "fake-request" } },
          { status: value.status },
        );
      }
      if (isNoContent(value)) return new Response(null, { status: 204 });
      return Response.json(value as object);
    }
    missed.push(`${method} ${url.pathname}`);
    return Response.json(
      { error: { code: "server.not_found", message: "server.not_found", requestId: "fake-request" } },
      { status: 404 },
    );
  };

  return {
    calls,
    stop() {
      if (stopped) return;
      stopped = true;
      globalThis.fetch = before;
      if (missed.length > 0) {
        throw new Error(`fakeApi: no planned answer for ${missed.join(", ")}`);
      }
    },
  };
}
