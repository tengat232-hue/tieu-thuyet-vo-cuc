/** Fake API for tests: answers have the types of the OpenAPI schema (FE-01). */
import type { Operation, PathParams, PathsWith, SuccessBody } from "../lib/api/request";

type Method = "get" | "post" | "put" | "patch" | "delete";
type Route = { [M in Method]: `${Uppercase<M>} ${PathsWith<M>}` }[Method];
type OperationOf<R> = R extends `${infer M} ${infer P}` ? Operation<P, Lowercase<M>> : never;

const ERROR = Symbol("error");
const EMPTY = Symbol("empty");
export type FakeError = { [ERROR]: { status: number; code: string } };
export type FakeNoContent = { [EMPTY]: true };

type Success<Body> = [Body] extends [undefined] ? FakeNoContent : Body;
type Answer<R> = Success<SuccessBody<OperationOf<R>>> | FakeError;
type Handler<R> = (params: PathParams<OperationOf<R>>, body: unknown) => Answer<R>;

export type FakeAnswers = { [R in Route]?: Answer<R> | Handler<R> };
export type FakeCall = { route: string; params: Record<string, string>; body: unknown };
export type FakeApi = { calls: FakeCall[]; stop(): void };

export const noContent: FakeNoContent = { [EMPTY]: true };

export function fakeError(status: number, code: string): FakeError {
  return { [ERROR]: { status, code } };
}

function pathParams(pattern: string, path: string): Record<string, string> | undefined {
  const names = pattern.split("/");
  const parts = path.split("/");
  if (names.length !== parts.length) return undefined;
  const params: Record<string, string> = {};
  for (const [i, name] of names.entries()) {
    if (/^\{.*\}$/.test(name)) params[name.slice(1, -1)] = decodeURIComponent(parts[i]);
    else if (name !== parts[i]) return undefined;
  }
  return params;
}

function response(answer: object): Response {
  if (EMPTY in answer) return new Response(null, { status: 204 });
  if (ERROR in answer) {
    const { status, code } = (answer as FakeError)[ERROR];
    return Response.json({ error: { code, message: code, requestId: "test" } }, { status });
  }
  return Response.json(answer);
}

/** Replaces `globalThis.fetch` until `stop()`, which fails if a request had no answer. */
export function fakeApi(answers: FakeAnswers): FakeApi {
  const before = globalThis.fetch;
  const calls: FakeCall[] = [];
  const unplanned: string[] = [];
  globalThis.fetch = async (input, init) => {
    const request = input instanceof Request ? input : undefined;
    const method = (init?.method ?? request?.method ?? "GET").toUpperCase();
    const { pathname } = new URL(request?.url ?? String(input), "http://test");
    for (const [route, answer] of Object.entries(answers)) {
      const [routeMethod, pattern] = route.split(" ");
      const params = routeMethod === method ? pathParams(pattern, pathname) : undefined;
      if (!params) continue;
      const text = typeof init?.body === "string" ? init.body : await request?.text();
      const body: unknown = text ? JSON.parse(text) : undefined;
      calls.push({ route, params, body });
      const handler = answer as object | ((params: object, body: unknown) => object);
      return response(typeof handler === "function" ? handler(params, body) : handler);
    }
    unplanned.push(`${method} ${pathname}`);
    throw new TypeError(`no fake answer for ${method} ${pathname}`);
  };
  return {
    calls,
    stop() {
      globalThis.fetch = before;
      const missing = unplanned.splice(0);
      if (missing.length > 0) throw new Error(`requests without a fake answer: ${missing.join(", ")}`);
    },
  };
}
